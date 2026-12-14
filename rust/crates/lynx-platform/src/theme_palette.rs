//! Port of the palette and colour-maths part of `src/core/ThemePalette.cpp`: user themes derive every colour token
//! from the accent and background the user picks.

pub const DEFAULT_ACCENT: u32 = 0xffe5383b; // LYNX red
pub const DEFAULT_BACKGROUND: u32 = 0xff15161a; // the app background (token bg1)

pub const TEXT_CONTRAST_FLOOR: f64 = 4.5;
pub const PART_CONTRAST_FLOOR: f64 = 3.0;
pub const DISABLED_CONTRAST_FLOOR: f64 = 3.0;

/// Every themeable token of the UI (ARGB).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Palette {
    pub bg0: u32,
    pub bg1: u32,
    pub bg2: u32,
    pub bg3: u32,
    pub bg4: u32,
    pub bg5: u32,
    pub bg6: u32,
    pub border: u32,
    pub border_strong: u32,
    pub text_primary: u32,
    pub text_secondary: u32,
    pub text_disabled: u32,
    pub accent: u32,
    pub accent_hover: u32,
    pub accent_pressed: u32,
    pub accent_muted: u32,
    pub on_accent: u32,
    pub selection_fill: u32,
    pub knob_arc: u32,
    pub knob_track: u32,
    pub step_off: u32,
    pub step_off_alt: u32,
    pub step_note: u32,
    pub grid_bar: u32,
    pub grid_beat: u32,
    pub grid_step: u32,
    pub key_black: u32,
    pub row_white: u32,
    pub row_black: u32,
    pub note_soft: u32,
    pub note_hard: u32,
    pub note_muted: u32,
    pub led_off: u32,
    pub outline: u32,
}

const BUILT_IN: Palette = Palette {
    bg0: 0xff0e0f12,
    bg1: 0xff15161a,
    bg2: 0xff1b1d22,
    bg3: 0xff23262c,
    bg4: 0xff2c2f37,
    bg5: 0xff363a43,
    bg6: 0xff434852,
    border: 0xff2a2d34,
    border_strong: 0xff3b3f48,
    text_primary: 0xffeceef2,
    text_secondary: 0xffa1a6b0,
    text_disabled: 0xff767b85,
    accent: 0xffe5383b,
    accent_hover: 0xfff2545a,
    accent_pressed: 0xffc12a30,
    accent_muted: 0xff5c1f24,
    on_accent: 0xffffffff,
    selection_fill: 0x2ee5383b,
    knob_arc: 0xffc5c9d1,
    knob_track: 0xff444955,
    step_off: 0xff2a2d34,
    step_off_alt: 0xff4c3f46,
    step_note: 0xffe8a3a6,
    grid_bar: 0xff3a3e47,
    grid_beat: 0xff262930,
    grid_step: 0xff1d1f24,
    key_black: 0xff17181c,
    row_white: 0xff1c1e23,
    row_black: 0xff16171b,
    note_soft: 0xffb3545a,
    note_hard: 0xffff6b6e,
    note_muted: 0xff4a4e57,
    led_off: 0xff3a3e47,
    outline: 0xff747983,
};

pub const STEP_GROUP_LIFT: f64 = 0.10;
pub const STEP_GROUP_TINT: f64 = 0.09;

fn red(c: u32) -> i32 {
    ((c >> 16) & 0xff) as i32
}
fn green(c: u32) -> i32 {
    ((c >> 8) & 0xff) as i32
}
fn blue(c: u32) -> i32 {
    (c & 0xff) as i32
}

fn rgb(r: i32, g: i32, b: i32) -> u32 {
    0xff000000 | ((r.clamp(0, 255) as u32) << 16) | ((g.clamp(0, 255) as u32) << 8) | b.clamp(0, 255) as u32
}

pub fn mix(a: u32, b: u32, amount: f64) -> u32 {
    let t = amount.clamp(0.0, 1.0);
    let channel = |x: i32, y: i32| (x as f64 + (y - x) as f64 * t).round() as i32;
    rgb(channel(red(a), red(b)), channel(green(a), green(b)), channel(blue(a), blue(b)))
}

pub fn relative_luminance(argb: u32) -> f64 {
    let linear = |v: i32| {
        let c = v as f64 / 255.0;
        if c <= 0.03928 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
    };
    0.2126 * linear(red(argb)) + 0.7152 * linear(green(argb)) + 0.0722 * linear(blue(argb))
}

pub fn contrast_ratio(a: u32, b: u32) -> f64 {
    let la = relative_luminance(a);
    let lb = relative_luminance(b);
    (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
}

pub fn readable_text_on(background: u32) -> u32 {
    const WHITE: u32 = 0xffffffff;
    const DARK: u32 = 0xff111214;
    // white wins ties: LYNX's accent keeps its white text unless the colour is clearly light
    if contrast_ratio(WHITE, background) * 1.7 >= contrast_ratio(DARK, background) { WHITE } else { DARK }
}

/// `colour` moved away from `background` just far enough to reach `ratio`; unchanged when it already does.
pub fn with_contrast(colour: u32, background: u32, ratio: f64) -> u32 {
    let colour = colour | 0xff000000;
    if contrast_ratio(colour, background) >= ratio {
        return colour;
    }
    let dark_background = relative_luminance(background) < relative_luminance(colour)
        || (relative_luminance(background) == relative_luminance(colour) && relative_luminance(background) < 0.18);
    let targets = if dark_background {
        [0xffffffffu32, 0xff000000]
    } else {
        [0xff000000, 0xffffffff]
    };
    for target in targets {
        if contrast_ratio(target, background) < ratio {
            continue;
        }
        let (mut lo, mut hi) = (0.0, 1.0); // the least amount of `target` that reaches the ratio
        for _ in 0..24 {
            let m = 0.5 * (lo + hi);
            if contrast_ratio(mix(colour, target, m), background) >= ratio {
                hi = m;
            } else {
                lo = m;
            }
        }
        let mut amount = hi;
        while amount <= 1.0 {
            // (rounding to 8 bits may land just short)
            let c = mix(colour, target, amount);
            if contrast_ratio(c, background) >= ratio {
                return c;
            }
            amount += 1.0 / 512.0;
        }
        return target;
    }
    if contrast_ratio(0xffffffff, background) >= contrast_ratio(0xff000000, background) { 0xffffffff } else { 0xff000000 }
}

fn surface(token: u32, background: u32, light: bool) -> u32 {
    let base = BUILT_IN.bg1;
    let sign = if light { -1 } else { 1 };
    rgb(
        red(background) + sign * (red(token) - red(base)),
        green(background) + sign * (green(token) - green(base)),
        blue(background) + sign * (blue(token) - blue(base)),
    )
}

pub fn derive_palette(accent_in: u32, background_in: u32) -> Palette {
    let accent = accent_in | 0xff000000;
    let background = background_in | 0xff000000;
    if accent == BUILT_IN.accent && background == BUILT_IN.bg1 {
        return BUILT_IN;
    }
    let mut p = BUILT_IN;
    let light = relative_luminance(background) > 0.4;

    for token in [
        &mut p.bg0,
        &mut p.bg1,
        &mut p.bg2,
        &mut p.bg3,
        &mut p.bg4,
        &mut p.bg5,
        &mut p.bg6,
        &mut p.border,
        &mut p.border_strong,
        &mut p.knob_track,
        &mut p.step_off,
        &mut p.grid_bar,
        &mut p.grid_beat,
        &mut p.grid_step,
        &mut p.key_black,
        &mut p.row_white,
        &mut p.row_black,
        &mut p.note_muted,
        &mut p.led_off,
        &mut p.outline,
    ] {
        *token = surface(*token, background, light);
    }

    if light {
        p.text_primary = 0xff16181c;
        p.text_secondary = 0xff4c515b;
        p.text_disabled = 0xff8d929b;
        p.knob_arc = 0xff4c515b;
    }
    // a mid-grey background where the dark theme's text would not read: the readable one
    if contrast_ratio(p.text_primary, p.bg2) < 4.5 {
        p.text_primary = readable_text_on(p.bg2);
    }

    if accent == BUILT_IN.accent {
        p.accent_muted = mix(background, accent, 0.34);
    } else {
        p.accent = accent;
        p.accent_hover = mix(accent, 0xffffffff, 0.14);
        p.accent_pressed = mix(accent, 0xff000000, 0.18);
        p.accent_muted = mix(background, accent, 0.34);
        p.on_accent = readable_text_on(accent);
        p.selection_fill = (accent & 0x00ffffff) | 0x2e000000;
        p.step_note = mix(accent, if light { 0xff000000 } else { 0xffffffff }, 0.55);
        p.note_hard = mix(accent, 0xffffffff, 0.26);
        p.note_soft = mix(accent, 0xff808080, 0.42);
    }
    p.step_off_alt = mix(mix(p.step_off, p.text_primary, STEP_GROUP_LIFT), p.accent, STEP_GROUP_TINT);

    p.text_secondary = with_contrast(p.text_secondary, p.bg3, TEXT_CONTRAST_FLOOR);
    p.text_disabled = with_contrast(p.text_disabled, p.bg3, DISABLED_CONTRAST_FLOOR);
    p.outline = with_contrast(p.outline, p.bg4, PART_CONTRAST_FLOOR);
    p
}

pub fn default_palette() -> Palette {
    BUILT_IN
}

pub fn to_hex(argb: u32) -> String {
    format!("#{:06X}", argb & 0x00ffffff)
}

pub fn parse_hex(text: &str) -> Option<u32> {
    let mut text: String = text.chars().filter(|c| !c.is_whitespace()).collect();
    if text.starts_with("0x") || text.starts_with("0X") {
        text = text[2..].to_owned();
    } else if let Some(rest) = text.strip_prefix('#') {
        text = rest.to_owned();
    }
    if text.len() == 3 {
        let b = text.as_bytes();
        text = format!("{}{}{}{}{}{}", b[0] as char, b[0] as char, b[1] as char, b[1] as char, b[2] as char, b[2] as char);
    }
    if text.len() == 8 {
        // AARRGGBB: the alpha is dropped (themes are opaque)
        text = text[2..].to_owned();
    }
    if text.len() != 6 {
        return None;
    }
    let mut value = 0u32;
    for c in text.chars() {
        value <<= 4;
        value |= c.to_digit(16)?;
    }
    Some(0xff000000 | value)
}

/// How the workspace image is laid out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImageFit {
    Fill,
    Fit,
    Stretch,
    Tile,
    Centre,
}

pub const IMAGE_FIT_COUNT: usize = 5;
pub const ALL_IMAGE_FITS: [ImageFit; IMAGE_FIT_COUNT] =
    [ImageFit::Fill, ImageFit::Fit, ImageFit::Stretch, ImageFit::Tile, ImageFit::Centre];

pub fn image_fit_id(fit: ImageFit) -> &'static str {
    match fit {
        ImageFit::Fill => "fill",
        ImageFit::Fit => "fit",
        ImageFit::Stretch => "stretch",
        ImageFit::Tile => "tile",
        ImageFit::Centre => "centre",
    }
}

pub fn image_fit_from_id(id: &str) -> ImageFit {
    for fit in ALL_IMAGE_FITS {
        if id == image_fit_id(fit) {
            return fit;
        }
    }
    if id == "center" {
        return ImageFit::Centre;
    }
    ImageFit::Fill
}

// --- a theme's spec -----------------------------------------------------------------------------------------------

pub const GRID_INTENSITY_MIN: f64 = 0.6;
pub const GRID_INTENSITY_MAX: f64 = 1.6;
pub const METER_YELLOW_MIN: f32 = -40.0;
pub const METER_YELLOW_MAX: f32 = -1.0;
pub const METER_RED_MIN: f32 = -20.0;
pub const METER_RED_MAX: f32 = 6.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuStyle {
    LynxDark,
    FlClassic,
}

pub fn menu_style_id(style: MenuStyle) -> &'static str {
    match style {
        MenuStyle::FlClassic => "flClassic",
        MenuStyle::LynxDark => "lynx",
    }
}

pub fn menu_style_from_id(id: &str) -> MenuStyle {
    if id == "flClassic" { MenuStyle::FlClassic } else { MenuStyle::LynxDark }
}

/// FL's colour dots on its Theme page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dot {
    Selection = 0,
    Highlight,
    Mute,
    Option,
    Steps,
    Meters,
    Waves,
    Text,
    Tracks,
}

pub const DOT_COUNT: usize = 9;

pub fn dot_id(dot: Dot) -> &'static str {
    ["selection", "highlight", "mute", "option", "steps", "meters", "waves", "text", "tracks"][dot as usize]
}

/// A theme: what a .lynxtheme file holds and what Options › Theme edits.
#[derive(Clone, Debug, PartialEq)]
pub struct Spec {
    pub name: String,
    /// FL's Adjustments: hue in degrees (-180..180), the others -1..1.
    pub hue: f32,
    pub saturation: f32,
    pub brightness: f32,
    pub contrast: f32,
    pub text: f32,
    /// FL's colour dots (Dot order); 0 = the theme's own colour
    pub dots: [u32; DOT_COUNT],
    pub accent: u32,
    pub background: u32,
    /// the workspace backdrop's colour; 0 = automatic
    pub workspace: u32,
    pub image: String,
    pub fit: ImageFit,
    pub image_opacity: f32,
    pub dim: f32,
    pub startup_sound: String,
    pub grid_intensity: f32,
    pub menu_style: MenuStyle,
    pub clips_use_note_colours: bool,
    pub meter_zones: bool,
    pub meter_yellow_db: f32,
    pub meter_red_db: f32,
    pub tracks_from_accent: bool,
    pub soft: bool,
}

impl Default for Spec {
    fn default() -> Self {
        Self {
            name: "LYNX".to_owned(),
            hue: 0.0,
            saturation: 0.0,
            brightness: 0.0,
            contrast: 0.0,
            text: 0.0,
            dots: [0; DOT_COUNT],
            accent: DEFAULT_ACCENT,
            background: DEFAULT_BACKGROUND,
            workspace: 0,
            image: String::new(),
            fit: ImageFit::Fill,
            image_opacity: 1.0,
            dim: 0.0,
            startup_sound: String::new(),
            grid_intensity: 1.0,
            menu_style: MenuStyle::LynxDark,
            clips_use_note_colours: false,
            meter_zones: false,
            meter_yellow_db: -6.0,
            meter_red_db: 0.0,
            tracks_from_accent: true,
            soft: false,
        }
    }
}

impl Spec {
    pub fn has_adjustments(&self) -> bool {
        self.hue != 0.0 || self.saturation != 0.0 || self.brightness != 0.0 || self.contrast != 0.0 || self.text != 0.0
    }

    pub fn has_dots(&self) -> bool {
        self.dots.iter().any(|c| *c != 0)
    }

    pub fn is_default_look(&self) -> bool {
        self.accent == DEFAULT_ACCENT
            && self.background == DEFAULT_BACKGROUND
            && self.workspace == 0
            && self.image.is_empty()
            && !self.has_adjustments()
            && !self.has_dots()
            && !self.clips_use_note_colours
            && !self.meter_zones
            && !self.soft
    }
}

/// The bar, beat and step lines pushed away from (or towards) the field they sit on by `intensity`; 1 = unchanged.
pub fn with_grid_intensity(mut p: Palette, intensity: f64) -> Palette {
    let k = intensity.clamp(GRID_INTENSITY_MIN, GRID_INTENSITY_MAX);
    if (k - 1.0).abs() < 1.0e-6 {
        return p;
    }
    let field = p.row_white;
    let scale = |line: u32| {
        let channel = |f: i32, l: i32| (f as f64 + (l - f) as f64 * k).round() as i32;
        rgb(channel(red(field), red(line)), channel(green(field), green(line)), channel(blue(field), blue(line)))
    };
    p.grid_bar = scale(p.grid_bar);
    p.grid_beat = scale(p.grid_beat);
    p.grid_step = scale(p.grid_step);
    p
}

/// The palette a theme draws with: derivePalette, then its grid line intensity.
pub fn palette_for(spec: &Spec) -> Palette {
    with_grid_intensity(derive_palette(spec.accent, spec.background), spec.grid_intensity as f64)
}

/// The built-in themes ("LYNX" first = the default look).
pub fn built_in_themes() -> Vec<Spec> {
    [
        ("LYNX", DEFAULT_ACCENT, DEFAULT_BACKGROUND),
        ("Ocean", 0xff3d8bfd, 0xff12161d),
        ("Emerald", 0xff2fbf71, 0xff131715),
        ("Amber", 0xfff0a020, 0xff17150f),
        ("Violet", 0xff9d6bff, 0xff16141c),
        ("Graphite", 0xffd5d8de, 0xff141414),
    ]
    .into_iter()
    .map(|(name, accent, background)| Spec { name: name.to_owned(), accent, background, ..Spec::default() })
    .collect()
}

/// The workspace backdrop colour of a theme (its own, or the palette's bg0).
pub fn workspace_colour(spec: &Spec) -> u32 {
    if spec.workspace != 0 { spec.workspace | 0xff000000 } else { derive_palette(spec.accent, spec.background).bg0 }
}

// --- one state language for every button kind ---------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ButtonKind {
    /// a filled text / icon button
    Secondary,
    /// a toolbar icon that acts once
    FlatMomentary,
    /// a toolbar icon that switches something on and off
    FlatToggle,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ButtonLook {
    pub fill: u32,
    pub edge: u32,
    pub content: u32,
}

fn with_alpha(c: u32, alpha: f64) -> u32 {
    let a = (alpha.clamp(0.0, 1.0) * ((c >> 24) & 0xff) as f64).round() as u32;
    (c & 0x00ffffff) | (a << 24)
}

pub const DEFAULT_ACCENT_TEXT_FILL: u32 = 0xffdd3336;
pub const ACCENT_TEXT_CONTRAST_FLOOR: f64 = 4.56;

pub fn accent_text_fill(p: &Palette) -> u32 {
    if (p.accent | 0xff000000) == DEFAULT_ACCENT && (p.on_accent | 0xff000000) == 0xffffffff {
        return DEFAULT_ACCENT_TEXT_FILL;
    }
    with_contrast(p.accent, p.on_accent, ACCENT_TEXT_CONTRAST_FLOOR)
}

pub fn button_look(p: &Palette, kind: ButtonKind, on: bool, hover_in: f64, down: bool, enabled: bool) -> ButtonLook {
    let hover = if enabled { hover_in.clamp(0.0, 1.0) } else { 0.0 };
    let flat = kind != ButtonKind::Secondary;
    // text drawn on the accent keeps its contrast; hover lights only the edge, pressed is accentPressed
    let accent_fill = if flat { p.accent } else { accent_text_fill(p) };
    let mut look = ButtonLook::default();

    if !enabled {
        look.fill = if on {
            with_alpha(accent_fill, 0.5)
        } else if flat {
            0
        } else {
            with_alpha(p.bg4, 0.5)
        };
        look.edge = if flat { 0 } else { with_alpha(p.outline, 0.5) };
        look.content = p.text_disabled;
        return look;
    }

    if on {
        look.fill = if down {
            p.accent_pressed
        } else if flat {
            mix(accent_fill, p.accent_hover, hover)
        } else {
            accent_fill
        };
        look.edge = if !flat && hover > 0.0 && !down { with_alpha(p.accent_hover, hover) } else { 0 };
        look.content = p.on_accent;
        return look;
    }

    match kind {
        ButtonKind::Secondary => {
            look.fill = if down { p.bg0 } else { mix(p.bg4, p.bg5, hover) };
            look.edge = p.outline;
            look.content = p.text_primary;
        }
        ButtonKind::FlatMomentary => {
            look.fill = if down { p.bg0 } else { with_alpha(p.bg5, hover) };
            look.edge = with_alpha(p.border_strong, if down { 1.0 } else { hover });
            look.content = mix(p.text_secondary, p.text_primary, if down { 1.0 } else { hover });
        }
        ButtonKind::FlatToggle => {
            // hover: an outline only (the fill would read as "on"); pressed keeps the accent's muted fill
            look.fill = if down { p.accent_muted } else { 0 };
            look.edge = with_alpha(p.accent, if down { 1.0 } else { 0.7 * hover });
            look.content = mix(p.text_secondary, p.accent_hover, if down { 1.0 } else { hover });
        }
    }
    look
}

// --- menu style -----------------------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MenuColours {
    pub background: u32,
    pub border: u32,
    pub text: u32,
    pub shortcut: u32,
    pub disabled: u32,
    pub band: u32,
    pub band_text: u32,
    pub hover: u32,
    pub hover_text: u32,
    pub separator: u32,
    pub check: u32,
}

pub fn menu_colours(p: &Palette, style: MenuStyle) -> MenuColours {
    if style == MenuStyle::FlClassic {
        // FL Studio 2026's menus: light grey, dark text, a darker section band, a slate hover with white text
        return MenuColours {
            background: 0xffbbc4c9,
            border: 0xff5f686d,
            text: 0xff0f1f29,
            shortcut: 0xff4c4e57,
            disabled: 0xff5e6870,
            band: 0xff919ca4,
            band_text: 0xff0f1f29,
            hover: 0xff5e6c75,
            hover_text: 0xffffffff,
            separator: 0xff949ca2,
            check: 0xff0f1f29,
        };
    }
    // LYNX's dark menus: the band between bg3 and bg5
    MenuColours {
        background: p.bg3,
        border: p.border_strong,
        text: p.text_primary,
        shortcut: p.text_secondary,
        disabled: p.text_disabled,
        band: mix(p.bg3, p.bg5, 0.55),
        band_text: p.text_secondary,
        hover: p.bg5,
        hover_text: p.text_primary,
        separator: mix(p.border, p.border_strong, 0.5),
        check: p.accent,
    }
}

/// One row of a long menu.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MenuRow {
    pub height: i32,
    pub separator: bool,
    pub header: bool,
}

/// Where a long menu breaks into two columns: the row after which the second column starts, or -1.
pub fn tall_menu_break(rows: &[MenuRow], max_height: i32) -> i32 {
    if rows.len() < 4 || max_height <= 0 {
        return -1;
    }
    let total: i32 = rows.iter().map(|r| r.height).sum();
    if total <= max_height {
        return -1;
    }
    // the boundaries: before a section header (best), after a separator
    let mut best = -1;
    let mut best_tallest = 0;
    let mut best_is_header = false;
    let mut above = 0;
    for i in 0..rows.len() - 1 {
        above += rows[i].height;
        let header = rows[i + 1].header;
        if !header && !rows[i].separator {
            continue;
        }
        if rows[i].header {
            // (never a header alone at the foot of a column)
            continue;
        }
        let tallest = above.max(total - above);
        // a header boundary wins over a separator one unless the separator's columns are clearly more even (3 rows)
        let better = best < 0
            || if header == best_is_header {
                tallest < best_tallest
            } else if header {
                tallest < best_tallest + 63
            } else {
                tallest + 63 < best_tallest
            };
        if better {
            best = i as i32;
            best_tallest = tallest;
            best_is_header = header;
        }
    }
    if best < 0 || best_tallest > max_height * 10 / 7 {
        // (two columns still taller than the screen: JUCE's own split)
        return -1;
    }
    best
}

// --- Hsv ------------------------------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Hsv {
    pub h: f64,
    pub s: f64,
    pub v: f64,
}

pub(crate) fn to_hsv(c: u32) -> Hsv {
    let (r, g, b) = (red(c) as f64 / 255.0, green(c) as f64 / 255.0, blue(c) as f64 / 255.0);
    let hi = r.max(g).max(b);
    let lo = r.min(g).min(b);
    let d = hi - lo;
    let mut h = 0.0;
    if d > 0.0 {
        if hi == r {
            h = 60.0 * ((g - b) / d % 6.0);
        } else if hi == g {
            h = 60.0 * ((b - r) / d + 2.0);
        } else {
            h = 60.0 * ((r - g) / d + 4.0);
        }
    }
    if h < 0.0 {
        h += 360.0;
    }
    Hsv { h, s: if hi > 0.0 { d / hi } else { 0.0 }, v: hi }
}

pub(crate) fn from_hsv(x: Hsv, alpha_of: u32) -> u32 {
    let mut h = x.h % 360.0;
    if h < 0.0 {
        h += 360.0;
    }
    let s = x.s.clamp(0.0, 1.0);
    let v = x.v.clamp(0.0, 1.0);
    let c = v * s;
    let hp = h / 60.0;
    let xx = c * (1.0 - (hp % 2.0 - 1.0).abs());
    let m = v - c;
    let (mut r, mut g, mut b) = (0.0, 0.0, 0.0);
    if hp < 1.0 {
        r = c;
        g = xx;
    } else if hp < 2.0 {
        r = xx;
        g = c;
    } else if hp < 3.0 {
        g = c;
        b = xx;
    } else if hp < 4.0 {
        g = xx;
        b = c;
    } else if hp < 5.0 {
        r = xx;
        b = c;
    } else {
        r = c;
        b = xx;
    }
    let out = rgb(
        ((r + m) * 255.0).round() as i32,
        ((g + m) * 255.0).round() as i32,
        ((b + m) * 255.0).round() as i32,
    );
    (out & 0x00ffffff) | (alpha_of & 0xff000000)
}

pub fn with_adjustments(mut p: Palette, spec: &Spec) -> Palette {
    if !spec.has_adjustments() {
        return p;
    }
    let hue = (spec.hue as f64).clamp(-180.0, 180.0);
    let sat = (spec.saturation as f64).clamp(-1.0, 1.0);
    let bright = (spec.brightness as f64).clamp(-1.0, 1.0);
    let contrast = (spec.contrast as f64).clamp(-1.0, 1.0);
    let text = (spec.text as f64).clamp(-1.0, 1.0);
    let light = relative_luminance(p.bg1) > 0.4;
    let pivot = to_hsv(p.bg3).v; // Contrast spreads the surfaces around the raised one

    let tint = |mut x: Hsv| {
        x.h += hue;
        x.s = if sat >= 0.0 { x.s + sat * (0.6 - x.s).max(0.0) } else { x.s * (1.0 + sat) };
        x
    };
    for token in [
        &mut p.bg0,
        &mut p.bg1,
        &mut p.bg2,
        &mut p.bg3,
        &mut p.bg4,
        &mut p.bg5,
        &mut p.bg6,
        &mut p.border,
        &mut p.border_strong,
        &mut p.knob_track,
        &mut p.step_off,
        &mut p.step_off_alt,
        &mut p.grid_bar,
        &mut p.grid_beat,
        &mut p.grid_step,
        &mut p.key_black,
        &mut p.row_white,
        &mut p.row_black,
        &mut p.note_muted,
        &mut p.led_off,
        &mut p.outline,
    ] {
        let old = *token;
        let mut x = tint(to_hsv(old));
        x.v = if bright >= 0.0 { x.v + bright * (1.0 - x.v) * 0.35 } else { x.v * (1.0 + bright * 0.6) };
        x.v = pivot + (x.v - pivot) * (1.0 + contrast * 0.8);
        *token = from_hsv(x, old);
    }
    // the text: away from the panels or towards them
    let away = if light { 0xff000000 } else { 0xffffffff };
    for token in [&mut p.text_primary, &mut p.text_secondary, &mut p.text_disabled, &mut p.knob_arc] {
        let old = *token;
        let tinted = from_hsv(tint(to_hsv(old)), old);
        *token = if text >= 0.0 { mix(tinted, away, text * 0.6) } else { mix(tinted, p.bg2, -text * 0.5) };
    }
    p
}

pub fn with_dots(mut p: Palette, spec: &Spec) -> Palette {
    let dot = |d: Dot| spec.dots[d as usize];
    let c = dot(Dot::Highlight);
    if c != 0 {
        p.accent_hover = c | 0xff000000;
    }
    let c = dot(Dot::Mute);
    if c != 0 {
        p.text_disabled = c | 0xff000000;
    }
    let c = dot(Dot::Text);
    if c != 0 {
        p.text_primary = c | 0xff000000;
    }
    let c = dot(Dot::Selection);
    if c != 0 {
        p.selection_fill = (c & 0x00ffffff) | (p.selection_fill & 0xff000000);
    }
    p
}

pub fn adjusted_palette(spec: &Spec) -> Palette {
    let mut p = with_adjustments(palette_for(spec), spec);
    if spec.has_adjustments() {
        p.text_secondary = with_contrast(p.text_secondary, p.bg3, TEXT_CONTRAST_FLOOR);
        p.text_disabled = with_contrast(p.text_disabled, p.bg3, DISABLED_CONTRAST_FLOOR);
        p.outline = with_contrast(p.outline, p.bg4, PART_CONTRAST_FLOOR);
    }
    with_dots(p, spec)
}

// --- tracks and lit steps -------------------------------------------------------------------------------------------

pub const FL_TRACK_GREY: u32 = 0xff485156;

pub fn muted_accent(accent: u32) -> u32 {
    // a Material-style muted shade: the accent's hue, its saturation brought down, FL's grey's brightness
    let mut x = to_hsv(accent);
    x.s = 0.35f64.min(x.s * 0.45);
    x.v = to_hsv(FL_TRACK_GREY).v + 0.03;
    from_hsv(x, 0xff000000)
}

pub fn default_track_colour(spec: &Spec) -> u32 {
    let dot = spec.dots[Dot::Tracks as usize];
    if dot != 0 {
        return dot | 0xff000000;
    }
    if spec.tracks_from_accent && (spec.accent | 0xff000000) != DEFAULT_ACCENT {
        return muted_accent(spec.accent);
    }
    FL_TRACK_GREY
}

pub const MIN_LIT_STEP_CONTRAST: f64 = 2.6;

pub fn lit_step_colour(channel_colour: u32, palette: &Palette) -> u32 {
    if (channel_colour & 0x00ffffff) == 0 {
        return palette.accent;
    }
    let colour = channel_colour | 0xff000000;
    let light_theme = relative_luminance(palette.step_off) > 0.4;
    let towards = if light_theme { 0xff000000 } else { 0xffffffff };
    for i in 0..=20 {
        let lit = mix(colour, towards, i as f64 * 0.05);
        if contrast_ratio(lit, palette.step_off) >= MIN_LIT_STEP_CONTRAST
            && contrast_ratio(lit, palette.step_off_alt) >= MIN_LIT_STEP_CONTRAST
        {
            return lit;
        }
    }
    palette.accent
}

#[cfg(test)]
mod tests {
    use super::*;

    // tests/Theme162Tests.inc
    #[test]
    fn default_palette_is_the_built_in_look() {
        let p = derive_palette(DEFAULT_ACCENT, DEFAULT_BACKGROUND);
        assert_eq!(p, default_palette());
        assert!(p.accent == 0xffe5383b && p.accent_hover == 0xfff2545a && p.accent_pressed == 0xffc12a30 && p.accent_muted == 0xff5c1f24);
        assert!(p.bg0 == 0xff0e0f12 && p.bg1 == 0xff15161a && p.bg6 == 0xff434852 && p.text_primary == 0xffeceef2 && p.on_accent == 0xffffffff);
        assert!(Spec::default().is_default_look());
        assert_eq!(workspace_colour(&Spec::default()), 0xff0e0f12);
        assert!(built_in_themes().len() >= 5);
        assert_eq!(built_in_themes()[0].accent, DEFAULT_ACCENT);
        assert_eq!(built_in_themes()[0].background, DEFAULT_BACKGROUND);
    }

    #[test]
    fn derived_palettes_keep_relations_and_contrast() {
        let navy = derive_palette(0xff3d8bfd, 0xff12161d);
        assert_eq!(navy.bg1, 0xff12161d);
        assert_eq!(navy.bg0, 0xff0b0f15); // bg1 - (7, 7, 8)
        assert_eq!(navy.bg2, 0xff181d25); // bg1 + (6, 7, 8)
        assert!(navy.accent == 0xff3d8bfd && navy.selection_fill == 0x2e3d8bfd);
        assert!(relative_luminance(navy.accent_hover) > relative_luminance(navy.accent));
        assert!(relative_luminance(navy.accent_pressed) < relative_luminance(navy.accent));
        for p in [navy, derive_palette(0xfff5e663, DEFAULT_BACKGROUND), derive_palette(0xff808080, DEFAULT_BACKGROUND)] {
            assert!(contrast_ratio(p.text_primary, p.bg2) >= 4.5);
            assert!(contrast_ratio(p.on_accent, p.accent) >= 3.0);
        }
        assert_eq!(derive_palette(0xfff5e663, DEFAULT_BACKGROUND).on_accent, 0xff111214);
        let light = derive_palette(0xffe5383b, 0xffffffff);
        assert!(contrast_ratio(light.text_primary, light.bg2) >= 7.0);
        assert!(relative_luminance(light.bg3) < relative_luminance(light.bg1));
    }

    #[test]
    fn hex_and_fit_ids() {
        assert_eq!(parse_hex("#E5383B"), Some(0xffe5383b));
        assert_eq!(parse_hex("e5383b"), Some(0xffe5383b));
        assert_eq!(parse_hex(" 0x12161D "), Some(0xff12161d));
        assert_eq!(parse_hex("#fa0"), Some(0xffffaa00));
        assert_eq!(parse_hex("80112233"), Some(0xff112233));
        assert_eq!(parse_hex("#12345"), None);
        assert_eq!(parse_hex("zzzzzz"), None);
        assert_eq!(parse_hex(""), None);
        assert_eq!(to_hex(0xffe5383b), "#E5383B");
        assert_eq!(mix(0xff000000, 0xffffffff, 0.5), 0xff808080);
        for fit in ALL_IMAGE_FITS {
            assert_eq!(image_fit_from_id(image_fit_id(fit)), fit);
        }
        assert_eq!(image_fit_from_id("center"), ImageFit::Centre);
        assert_eq!(image_fit_from_id("bogus"), ImageFit::Fill);
        assert_eq!(readable_text_on(0xff000000), 0xffffffff);
        assert_eq!(readable_text_on(0xffffffff), 0xff111214);
    }

    // tests/G1menus190jeTests.inc
    #[test]
    fn one_state_rule_for_every_button_kind() {
        let p = default_palette();
        let alpha = |c: u32| (c >> 24) as i32;
        let mut l = button_look(&p, ButtonKind::Secondary, false, 0.0, false, true);
        assert!(l.fill == p.bg4 && l.edge == p.outline && l.content == p.text_primary);
        assert_eq!(button_look(&p, ButtonKind::Secondary, false, 1.0, false, true).fill, p.bg5);
        assert_eq!(button_look(&p, ButtonKind::Secondary, false, 0.0, true, true).fill, p.bg0);
        l = button_look(&p, ButtonKind::Secondary, true, 0.0, false, true);
        assert!(contrast_ratio(l.content, l.fill) >= TEXT_CONTRAST_FLOOR);
        assert_eq!(button_look(&p, ButtonKind::Secondary, true, 0.0, true, true).fill, p.accent_pressed);
        assert_eq!(button_look(&p, ButtonKind::Secondary, true, 0.0, false, true).fill, DEFAULT_ACCENT_TEXT_FILL);
        assert_eq!(button_look(&p, ButtonKind::Secondary, true, 1.0, false, true).fill, DEFAULT_ACCENT_TEXT_FILL);
        assert!(contrast_ratio(p.on_accent, DEFAULT_ACCENT_TEXT_FILL) >= ACCENT_TEXT_CONTRAST_FLOOR);
        assert!(
            contrast_ratio(p.on_accent, button_look(&p, ButtonKind::Secondary, true, 0.0, true, true).fill)
                >= ACCENT_TEXT_CONTRAST_FLOOR
        );
        assert_eq!(button_look(&p, ButtonKind::FlatToggle, true, 0.0, false, true).fill, p.accent);
        let other = derive_palette(0xffff8c42, DEFAULT_BACKGROUND);
        assert!(contrast_ratio(other.on_accent, accent_text_fill(&other)) >= ACCENT_TEXT_CONTRAST_FLOOR);
        l = button_look(&p, ButtonKind::FlatMomentary, false, 0.0, false, true);
        assert!(alpha(l.fill) == 0 && alpha(l.edge) == 0);
        l = button_look(&p, ButtonKind::FlatMomentary, false, 1.0, false, true);
        assert!((l.fill & 0x00ffffff) == (p.bg5 & 0x00ffffff) && alpha(l.fill) == 255 && l.content == p.text_primary);
        l = button_look(&p, ButtonKind::FlatToggle, false, 1.0, false, true);
        assert_eq!(alpha(l.fill), 0);
        assert!((l.edge & 0x00ffffff) == (p.accent & 0x00ffffff) && alpha(l.edge) > 0 && l.content == p.accent_hover);
        l = button_look(&p, ButtonKind::FlatToggle, false, 0.0, true, true);
        assert!(
            (l.fill & 0x00ffffff) == (p.accent_muted & 0x00ffffff)
                && (l.edge & 0x00ffffff) == (p.accent & 0x00ffffff)
                && alpha(l.edge) == 255
        );
        assert_eq!(button_look(&p, ButtonKind::FlatToggle, true, 0.0, false, true).fill, p.accent);
        for kind in [ButtonKind::Secondary, ButtonKind::FlatMomentary, ButtonKind::FlatToggle] {
            let d = button_look(&p, kind, false, 1.0, false, false);
            assert_eq!(d.content, p.text_disabled);
            assert_eq!(d, button_look(&p, kind, false, 0.0, false, false));
        }
        assert_eq!(alpha(button_look(&p, ButtonKind::Secondary, false, 0.0, false, false).fill), 128);
    }

    #[test]
    fn menu_colours_read() {
        let p = default_palette();
        let m = menu_colours(&p, MenuStyle::LynxDark);
        assert!(m.background == p.bg3 && m.band == 0xff2d3139);
        assert!(contrast_ratio(m.text, m.background) >= TEXT_CONTRAST_FLOOR);
        assert!(contrast_ratio(m.shortcut, m.background) >= TEXT_CONTRAST_FLOOR);
        assert!(contrast_ratio(m.disabled, m.background) >= DISABLED_CONTRAST_FLOOR);
        assert!(contrast_ratio(m.hover_text, m.hover) >= TEXT_CONTRAST_FLOOR);
        assert!(contrast_ratio(m.band_text, m.band) >= TEXT_CONTRAST_FLOOR);
    }

    #[test]
    fn fl_classic_menu_style() {
        let p = default_palette();
        assert_eq!(menu_style_from_id(menu_style_id(MenuStyle::FlClassic)), MenuStyle::FlClassic);
        assert!(menu_style_from_id("lynx") == MenuStyle::LynxDark && menu_style_from_id("bogus") == MenuStyle::LynxDark);
        let fl = menu_colours(&p, MenuStyle::FlClassic);
        assert!(fl.background == 0xffbbc4c9 && fl.text == 0xff0f1f29 && fl.band == 0xff919ca4 && fl.hover == 0xff5e6c75);
        assert!(contrast_ratio(fl.text, fl.background) >= TEXT_CONTRAST_FLOOR);
        assert!(contrast_ratio(fl.shortcut, fl.background) >= TEXT_CONTRAST_FLOOR);
        assert!(contrast_ratio(fl.disabled, fl.background) >= DISABLED_CONTRAST_FLOOR);
        assert!(contrast_ratio(fl.hover_text, fl.hover) >= TEXT_CONTRAST_FLOOR);
        assert!(contrast_ratio(fl.band_text, fl.band) >= TEXT_CONTRAST_FLOOR);
        assert_eq!(Spec::default().menu_style, MenuStyle::LynxDark);
    }

    #[test]
    fn tall_menus_break_at_a_group() {
        let item = || MenuRow { height: 21, separator: false, header: false };
        let sep = || MenuRow { height: 5, separator: true, header: false };
        let head = || MenuRow { height: 17, separator: false, header: true };
        let mut rows: Vec<MenuRow> = (0..10).map(|_| item()).collect();
        assert_eq!(tall_menu_break(&rows, 756), -1);
        rows.clear();
        for _ in 0..6 {
            rows.push(head());
            for _ in 0..10 {
                rows.push(item());
            }
        }
        let at = tall_menu_break(&rows, 756);
        assert_eq!(at, 32);
        assert!(rows[at as usize + 1].header);
        rows.clear();
        for group in 0..4 {
            for _ in 0..12 {
                rows.push(item());
            }
            if group < 3 {
                rows.push(sep());
            }
        }
        let at_sep = tall_menu_break(&rows, 756);
        assert!(at_sep >= 0 && rows[at_sep as usize].separator && at_sep == 25);
        rows = vec![item(); 60];
        assert_eq!(tall_menu_break(&rows, 756), -1);
        rows.clear();
        rows.push(head());
        for _ in 0..100 {
            rows.push(item());
        }
        rows.push(head());
        for _ in 0..100 {
            rows.push(item());
        }
        assert_eq!(tall_menu_break(&rows, 756), -1);
    }

    #[test]
    fn grid_line_intensity() {
        let p = default_palette();
        assert_eq!(with_grid_intensity(p, 1.0), p);
        assert_eq!(palette_for(&Spec::default()), p);
        let strong = with_grid_intensity(p, 1.5);
        let soft = with_grid_intensity(p, 0.6);
        assert!(contrast_ratio(strong.grid_beat, p.row_white) > contrast_ratio(p.grid_beat, p.row_white));
        assert!(contrast_ratio(soft.grid_beat, p.row_white) < contrast_ratio(p.grid_beat, p.row_white));
        assert!(contrast_ratio(strong.grid_bar, p.row_white) > contrast_ratio(p.grid_bar, p.row_white));
        assert_eq!(with_grid_intensity(p, 9.0), with_grid_intensity(p, GRID_INTENSITY_MAX));
        assert!(strong.bg3 == p.bg3 && strong.text_primary == p.text_primary);
        let spec = Spec { grid_intensity: 1.5, ..Spec::default() };
        assert_eq!(palette_for(&spec), strong);
    }

    // tests/Polish190jpTests.inc
    #[test]
    fn adjustments_none_keep_the_palette_bit_identical() {
        assert_eq!(with_adjustments(default_palette(), &Spec::default()), default_palette());
        assert_eq!(adjusted_palette(&Spec::default()), default_palette());
        for t in built_in_themes() {
            assert_eq!(adjusted_palette(&t), derive_palette(t.accent, t.background));
        }
        assert!(Spec::default().is_default_look() && !Spec::default().has_adjustments() && !Spec::default().has_dots());
    }

    #[test]
    fn adjustments_move_the_surfaces_and_text_not_the_accent() {
        let base = default_palette();
        let mut spec = Spec::default();
        spec.brightness = 1.0;
        let bright = adjusted_palette(&spec);
        assert!(relative_luminance(bright.bg1) > relative_luminance(base.bg1) && relative_luminance(bright.bg4) > relative_luminance(base.bg4));
        assert!(bright.accent == base.accent && bright.accent_hover == base.accent_hover && bright.on_accent == base.on_accent);
        assert!(!spec.is_default_look() && spec.has_adjustments());
        spec.brightness = -1.0;
        assert!(relative_luminance(adjusted_palette(&spec).bg2) < relative_luminance(base.bg2));

        spec = Spec { contrast: 1.0, ..Spec::default() };
        let spread = adjusted_palette(&spec);
        assert!(contrast_ratio(spread.bg0, spread.bg6) > contrast_ratio(base.bg0, base.bg6));
        spec.contrast = -1.0;
        let flat = adjusted_palette(&spec);
        assert!(contrast_ratio(flat.bg0, flat.bg6) < contrast_ratio(base.bg0, base.bg6));

        spec = Spec { text: 1.0, ..Spec::default() };
        assert!(contrast_ratio(adjusted_palette(&spec).text_secondary, base.bg2) > contrast_ratio(base.text_secondary, base.bg2));
        spec.text = -1.0;
        assert!(contrast_ratio(adjusted_palette(&spec).text_primary, base.bg2) < contrast_ratio(base.text_primary, base.bg2));

        spec = Spec { hue: 180.0, saturation: 1.0, ..Spec::default() };
        let tinted = adjusted_palette(&spec);
        assert!(tinted.bg2 != base.bg2 && tinted.accent == base.accent);
        let (r, b) = (((tinted.bg3 >> 16) & 0xff) as i32, (tinted.bg3 & 0xff) as i32);
        let (r0, b0) = (((base.bg3 >> 16) & 0xff) as i32, (base.bg3 & 0xff) as i32);
        assert_ne!(b - r, b0 - r0);
    }

    #[test]
    fn colour_dots_set_their_tokens() {
        let mut spec = Spec::default();
        spec.dots[Dot::Highlight as usize] = 0xff30a5ff;
        spec.dots[Dot::Selection as usize] = 0xff00ff00;
        spec.dots[Dot::Text as usize] = 0xffffffff;
        spec.dots[Dot::Mute as usize] = 0xff808080;
        let p = adjusted_palette(&spec);
        assert!(p.accent_hover == 0xff30a5ff && p.text_primary == 0xffffffff && p.text_disabled == 0xff808080);
        assert_eq!(p.selection_fill, 0x2e00ff00);
        assert_eq!(p.accent, DEFAULT_ACCENT);
        assert!(spec.has_dots() && !spec.is_default_look());
        assert!(dot_id(Dot::Selection) == "selection" && dot_id(Dot::Text) == "text" && DOT_COUNT == 9 && dot_id(Dot::Tracks) == "tracks");
    }

    // tests/Issues190qjTests.inc: issue238_presets_give_tracks_a_muted_accent
    #[test]
    fn presets_give_tracks_a_muted_accent() {
        let hsv = |c: u32| {
            let (r, g, b) = (((c >> 16) & 0xff) as f64 / 255.0, ((c >> 8) & 0xff) as f64 / 255.0, (c & 0xff) as f64 / 255.0);
            let hi = r.max(g).max(b);
            let lo = r.min(g).min(b);
            (if hi > 0.0 { (hi - lo) / hi } else { 0.0 }, hi)
        };
        assert_eq!(default_track_colour(&Spec::default()), FL_TRACK_GREY);
        let grey_v = hsv(FL_TRACK_GREY).1;
        let mut tinted = 0;
        for preset in built_in_themes() {
            let c = default_track_colour(&preset);
            if preset.accent == DEFAULT_ACCENT {
                assert_eq!(c, FL_TRACK_GREY);
                continue;
            }
            tinted += 1;
            let (s, v) = hsv(c);
            assert!(c != FL_TRACK_GREY && s <= 0.36 && (v - grey_v - 0.03).abs() < 0.01);
            assert!(contrast_ratio(0xffffffff, c) >= 4.5);
            if hsv(preset.accent).0 > 0.3 {
                assert!(contrast_ratio(c, FL_TRACK_GREY) < 1.3 && muted_accent(preset.accent) == c);
            }
            let off = Spec { tracks_from_accent: false, ..preset.clone() };
            assert_eq!(default_track_colour(&off), FL_TRACK_GREY);
            let mut dot = preset.clone();
            dot.dots[Dot::Tracks as usize] = 0xff102030;
            assert_eq!(default_track_colour(&dot), 0xff102030);
        }
        assert_eq!(tinted, built_in_themes().len() - 1);
        let amber = muted_accent(0xfff0a020);
        let ocean = muted_accent(0xff3d8bfd);
        assert!(((amber >> 16) & 0xff) > (amber & 0xff) && (ocean & 0xff) > ((ocean >> 16) & 0xff));
    }
}
