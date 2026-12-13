//! Port of `src/core/ThemePalette.h` + `src/core/ThemePalette.cpp` (the pure-logic core of `src/ui/Theme.cpp`):
//! palette derivation from accent + background, contrast floors, unified button state language, grid intensity,
//! menu colours, tall-menu column break, lit step colours, adjustments, colour dots, hex parsing, and built-in themes.

/// LYNX red accent.
pub const DEFAULT_ACCENT: u32 = 0xffe5383b;
/// Default app background (`bg1`).
pub const DEFAULT_BACKGROUND: u32 = 0xff15161a;

/// Every themeable token of `ui/Theme.h` (ARGB).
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

impl Default for Palette {
    fn default() -> Self {
        BUILT_IN
    }
}

pub const TEXT_CONTRAST_FLOOR: f64 = 4.5;
pub const PART_CONTRAST_FLOOR: f64 = 3.0;
pub const DISABLED_CONTRAST_FLOOR: f64 = 3.0;

pub const DEFAULT_ACCENT_TEXT_FILL: u32 = 0xffdd3336;
pub const ACCENT_TEXT_CONTRAST_FLOOR: f64 = 4.56;

pub const GRID_INTENSITY_MIN: f64 = 0.6;
pub const GRID_INTENSITY_MAX: f64 = 1.6;

pub const STEP_GROUP_LIFT: f64 = 0.10;
pub const STEP_GROUP_TINT: f64 = 0.09;
pub const MIN_LIT_STEP_CONTRAST: f64 = 2.6;

pub const FL_TRACK_GREY: u32 = 0xff485156;

pub const METER_YELLOW_MIN: f32 = -40.0;
pub const METER_YELLOW_MAX: f32 = -1.0;
pub const METER_RED_MIN: f32 = -20.0;
pub const METER_RED_MAX: f32 = 6.0;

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

#[inline]
fn red(c: u32) -> i32 {
    ((c >> 16) & 0xff) as i32
}

#[inline]
fn green(c: u32) -> i32 {
    ((c >> 8) & 0xff) as i32
}

#[inline]
fn blue(c: u32) -> i32 {
    (c & 0xff) as i32
}

#[inline]
fn rgb(r: i32, g: i32, b: i32) -> u32 {
    let clamp = |v: i32| v.clamp(0, 255) as u32;
    0xff000000 | (clamp(r) << 16) | (clamp(g) << 8) | clamp(b)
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

/// Mixes `a` toward `b` by `amount` (0..1), returning an opaque ARGB colour.
pub fn mix(a: u32, b: u32, amount: f64) -> u32 {
    let t = amount.clamp(0.0, 1.0);
    let channel = |x: i32, y: i32| (x as f64 + (y - x) as f64 * t).round() as i32;
    rgb(
        channel(red(a), red(b)),
        channel(green(a), green(b)),
        channel(blue(a), blue(b)),
    )
}

/// WCAG 2 relative luminance (0..1).
pub fn relative_luminance(argb: u32) -> f64 {
    let linear = |v: i32| {
        let c = v as f64 / 255.0;
        if c <= 0.03928 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * linear(red(argb)) + 0.7152 * linear(green(argb)) + 0.0722 * linear(blue(argb))
}

/// WCAG 2 contrast ratio (1..21).
pub fn contrast_ratio(a: u32, b: u32) -> f64 {
    let la = relative_luminance(a);
    let lb = relative_luminance(b);
    (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
}

/// White or near-black, whichever reads better on `background`.
pub fn readable_text_on(background: u32) -> u32 {
    const WHITE: u32 = 0xffffffff;
    const DARK: u32 = 0xff111214;
    if contrast_ratio(WHITE, background) * 1.7 >= contrast_ratio(DARK, background) {
        WHITE
    } else {
        DARK
    }
}

/// Moves `colour` away from `background` just far enough to reach `ratio`; unchanged when it already does.
pub fn with_contrast(colour: u32, background: u32, ratio: f64) -> u32 {
    let colour = colour | 0xff000000;
    if contrast_ratio(colour, background) >= ratio {
        return colour;
    }
    let lb = relative_luminance(background);
    let lc = relative_luminance(colour);
    let dark_background = lb < lc || (lb == lc && lb < 0.18);
    let targets = if dark_background {
        [0xffffffffu32, 0xff000000u32]
    } else {
        [0xff000000u32, 0xffffffffu32]
    };
    for target in targets {
        if contrast_ratio(target, background) < ratio {
            continue;
        }
        let mut lo = 0.0;
        let mut hi = 1.0;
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
            let c = mix(colour, target, amount);
            if contrast_ratio(c, background) >= ratio {
                return c;
            }
            amount += 1.0 / 512.0;
        }
        return target;
    }
    if contrast_ratio(0xffffffff, background) >= contrast_ratio(0xff000000, background) {
        0xffffffff
    } else {
        0xff000000
    }
}

/// LYNX's built-in palette (`derive_palette(DEFAULT_ACCENT, DEFAULT_BACKGROUND)`).
pub const fn default_palette() -> Palette {
    BUILT_IN
}

/// Derives the palette for an accent and a background (alpha is ignored: both are opaque).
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

fn with_alpha(c: u32, alpha: f64) -> u32 {
    let a = (alpha.clamp(0.0, 1.0) * (((c >> 24) & 0xff) as f64)).round() as u32;
    (c & 0x00ffffff) | (a << 24)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ButtonKind {
    Secondary,
    FlatMomentary,
    FlatToggle,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct ButtonLook {
    pub fill: u32,
    pub edge: u32,
    pub content: u32,
}

pub fn accent_text_fill(p: &Palette) -> u32 {
    if (p.accent | 0xff000000) == DEFAULT_ACCENT && (p.on_accent | 0xff000000) == 0xffffffff {
        return DEFAULT_ACCENT_TEXT_FILL;
    }
    with_contrast(p.accent, p.on_accent, ACCENT_TEXT_CONTRAST_FLOOR)
}

pub fn button_look(p: &Palette, kind: ButtonKind, on: bool, hover_in: f64, down: bool, enabled: bool) -> ButtonLook {
    let hover = if enabled { hover_in.clamp(0.0, 1.0) } else { 0.0 };
    let flat = kind != ButtonKind::Secondary;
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
        look.edge = if !flat && hover > 0.0 && !down {
            with_alpha(p.accent_hover, hover)
        } else {
            0
        };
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
            look.fill = if down { p.accent_muted } else { 0 };
            look.edge = with_alpha(p.accent, if down { 1.0 } else { 0.7 * hover });
            look.content = mix(p.text_secondary, p.accent_hover, if down { 1.0 } else { hover });
        }
    }
    look
}

pub fn with_grid_intensity(mut p: Palette, intensity: f64) -> Palette {
    let k = intensity.clamp(GRID_INTENSITY_MIN, GRID_INTENSITY_MAX);
    if (k - 1.0).abs() < 1.0e-6 {
        return p;
    }
    let field = p.row_white;
    let scale = |line: u32| {
        let ch = |f: i32, l: i32| (f as f64 + (l - f) as f64 * k).round() as i32;
        rgb(
            ch(red(field), red(line)),
            ch(green(field), green(line)),
            ch(blue(field), blue(line)),
        )
    };
    p.grid_bar = scale(p.grid_bar);
    p.grid_beat = scale(p.grid_beat);
    p.grid_step = scale(p.grid_step);
    p
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum MenuStyle {
    #[default]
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
    if id == "flClassic" {
        MenuStyle::FlClassic
    } else {
        MenuStyle::LynxDark
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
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

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct MenuRow {
    pub height: i32,
    pub separator: bool,
    pub header: bool,
}

pub fn tall_menu_break(rows: &[MenuRow], max_height: i32) -> i32 {
    if rows.len() < 4 || max_height <= 0 {
        return -1;
    }
    let total: i32 = rows.iter().map(|r| r.height).sum();
    if total <= max_height {
        return -1;
    }

    let mut best = -1i32;
    let mut best_tallest = 0i32;
    let mut best_is_header = false;
    let mut above = 0i32;
    for i in 0..(rows.len() - 1) {
        above += rows[i].height;
        let header = rows[i + 1].header;
        if !header && !rows[i].separator {
            continue;
        }
        if rows[i].header {
            continue;
        }
        let tallest = above.max(total - above);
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
        return -1;
    }
    best
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DigitDisplayColours<C> {
    pub fill: C,
    pub edge: C,
    pub text: C,
}

pub fn digit_display_colours<C>(
    bg0: C,
    border: C,
    accent: C,
    accent_hover: C,
    text_primary: C,
    text_disabled: C,
    hot: bool,
    dimmed: bool,
) -> DigitDisplayColours<C> {
    DigitDisplayColours {
        fill: bg0,
        edge: if hot { accent } else { border },
        text: if hot {
            accent_hover
        } else if dimmed {
            text_disabled
        } else {
            text_primary
        },
    }
}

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

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum ImageFit {
    #[default]
    Fill,
    Fit,
    Stretch,
    Tile,
    Centre,
}

pub const IMAGE_FIT_COUNT: usize = 5;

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
    match id {
        "fill" => ImageFit::Fill,
        "fit" => ImageFit::Fit,
        "stretch" => ImageFit::Stretch,
        "tile" => ImageFit::Tile,
        "centre" | "center" => ImageFit::Centre,
        _ => ImageFit::Fill,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(usize)]
pub enum Dot {
    Selection = 0,
    Highlight = 1,
    Mute = 2,
    Option = 3,
    Steps = 4,
    Meters = 5,
    Waves = 6,
    Text = 7,
    Tracks = 8,
}

pub const DOT_COUNT: usize = 9;

pub fn dot_id(dot: Dot) -> &'static str {
    const IDS: [&str; DOT_COUNT] = [
        "selection",
        "highlight",
        "mute",
        "option",
        "steps",
        "meters",
        "waves",
        "text",
        "tracks",
    ];
    IDS[dot as usize]
}

#[derive(Clone, Debug, PartialEq)]
pub struct Spec {
    pub name: String,
    pub hue: f32,
    pub saturation: f32,
    pub brightness: f32,
    pub contrast: f32,
    pub text: f32,
    pub dots: [u32; DOT_COUNT],
    pub accent: u32,
    pub background: u32,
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
            name: "LYNX".to_string(),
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
        self.hue != 0.0
            || self.saturation != 0.0
            || self.brightness != 0.0
            || self.contrast != 0.0
            || self.text != 0.0
    }

    pub fn has_dots(&self) -> bool {
        self.dots.iter().any(|&c| c != 0)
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

pub fn palette_for(spec: &Spec) -> Palette {
    with_grid_intensity(derive_palette(spec.accent, spec.background), spec.grid_intensity as f64)
}

#[derive(Clone, Copy)]
struct Hsv {
    h: f64,
    s: f64,
    v: f64,
}

fn to_hsv(c: u32) -> Hsv {
    let r = red(c) as f64 / 255.0;
    let g = green(c) as f64 / 255.0;
    let b = blue(c) as f64 / 255.0;
    let hi = r.max(g).max(b);
    let lo = r.min(g).min(b);
    let d = hi - lo;
    let mut h = 0.0;
    if d > 0.0 {
        if hi == r {
            h = 60.0 * (((g - b) / d) % 6.0);
        } else if hi == g {
            h = 60.0 * ((b - r) / d + 2.0);
        } else {
            h = 60.0 * ((r - g) / d + 4.0);
        }
    }
    if h < 0.0 {
        h += 360.0;
    }
    Hsv {
        h,
        s: if hi > 0.0 { d / hi } else { 0.0 },
        v: hi,
    }
}

fn from_hsv(x: Hsv, alpha_of: u32) -> u32 {
    let mut h = x.h % 360.0;
    if h < 0.0 {
        h += 360.0;
    }
    let s = x.s.clamp(0.0, 1.0);
    let v = x.v.clamp(0.0, 1.0);
    let c = v * s;
    let hp = h / 60.0;
    let xx = c * (1.0 - ((hp % 2.0) - 1.0).abs());
    let m = v - c;
    let (r, g, b) = if hp < 1.0 {
        (c, xx, 0.0)
    } else if hp < 2.0 {
        (xx, c, 0.0)
    } else if hp < 3.0 {
        (0.0, c, xx)
    } else if hp < 4.0 {
        (0.0, xx, c)
    } else if hp < 5.0 {
        (xx, 0.0, c)
    } else {
        (c, 0.0, xx)
    };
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
    let pivot = to_hsv(p.bg3).v;

    let tint = |mut x: Hsv| {
        x.h += hue;
        x.s = if sat >= 0.0 {
            x.s + sat * (0.6 - x.s).max(0.0)
        } else {
            x.s * (1.0 + sat)
        };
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
        let mut x = tint(to_hsv(*token));
        x.v = if bright >= 0.0 {
            x.v + bright * (1.0 - x.v) * 0.35
        } else {
            x.v * (1.0 + bright * 0.6)
        };
        x.v = pivot + (x.v - pivot) * (1.0 + contrast * 0.8);
        *token = from_hsv(x, *token);
    }

    let away = if light { 0xff000000 } else { 0xffffffff };
    let bg2 = p.bg2;
    for token in [
        &mut p.text_primary,
        &mut p.text_secondary,
        &mut p.text_disabled,
        &mut p.knob_arc,
    ] {
        let tinted = from_hsv(tint(to_hsv(*token)), *token);
        *token = if text >= 0.0 {
            mix(tinted, away, text * 0.6)
        } else {
            mix(tinted, bg2, -text * 0.5)
        };
    }
    p
}

pub fn with_dots(mut p: Palette, spec: &Spec) -> Palette {
    let dot = |d: Dot| spec.dots[d as usize];
    if let c @ 1..=u32::MAX = dot(Dot::Highlight) {
        p.accent_hover = c | 0xff000000;
    }
    if let c @ 1..=u32::MAX = dot(Dot::Mute) {
        p.text_disabled = c | 0xff000000;
    }
    if let c @ 1..=u32::MAX = dot(Dot::Text) {
        p.text_primary = c | 0xff000000;
    }
    if let c @ 1..=u32::MAX = dot(Dot::Selection) {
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

pub fn built_in_themes() -> Vec<Spec> {
    let make = |name: &str, accent: u32, background: u32| Spec {
        name: name.to_string(),
        accent,
        background,
        ..Spec::default()
    };
    vec![
        make("LYNX", DEFAULT_ACCENT, DEFAULT_BACKGROUND),
        make("Ocean", 0xff3d8bfd, 0xff12161d),
        make("Emerald", 0xff2fbf71, 0xff131715),
        make("Amber", 0xfff0a020, 0xff17150f),
        make("Violet", 0xff9d6bff, 0xff16141c),
        make("Graphite", 0xffd5d8de, 0xff141414),
    ]
}

pub fn workspace_colour(spec: &Spec) -> u32 {
    if spec.workspace != 0 {
        spec.workspace | 0xff000000
    } else {
        derive_palette(spec.accent, spec.background).bg0
    }
}

pub fn to_hex(argb: u32) -> String {
    const DIGITS: &[u8; 16] = b"0123456789ABCDEF";
    let mut s = String::with_capacity(7);
    s.push('#');
    for shift in [20, 16, 12, 8, 4, 0] {
        s.push(DIGITS[((argb >> shift) & 0xf) as usize] as char);
    }
    s
}

pub fn parse_hex(text_in: &str) -> Option<u32> {
    let mut text: String = text_in.chars().filter(|c| !c.is_whitespace()).collect();
    if text.starts_with("0x") || text.starts_with("0X") {
        text = text[2..].to_string();
    } else if text.starts_with('#') {
        text = text[1..].to_string();
    }
    if text.len() == 3 {
        let b = text.as_bytes();
        text = [b[0], b[0], b[1], b[1], b[2], b[2]]
            .iter()
            .map(|&c| c as char)
            .collect();
    }
    if text.len() == 8 {
        text = text[2..].to_string();
    }
    if text.len() != 6 {
        return None;
    }
    let mut value = 0u32;
    for b in text.bytes() {
        value <<= 4;
        value |= match b {
            b'0'..=b'9' => (b - b'0') as u32,
            b'a'..=b'f' => (b - b'a' + 10) as u32,
            b'A'..=b'F' => (b - b'A' + 10) as u32,
            _ => return None,
        };
    }
    Some(0xff000000 | value)
}

pub fn muted_accent(accent: u32) -> u32 {
    let mut x = to_hsv(accent);
    x.s = (x.s * 0.45).min(0.35);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn theme162_default_palette_is_the_built_in_look() {
        let p = derive_palette(DEFAULT_ACCENT, DEFAULT_BACKGROUND);
        assert_eq!(p, default_palette());
        assert_eq!(
            (p.accent, p.accent_hover, p.accent_pressed, p.accent_muted),
            (0xffe5383b, 0xfff2545a, 0xffc12a30, 0xff5c1f24)
        );
        assert_eq!(
            (p.bg0, p.bg1, p.bg6, p.text_primary, p.on_accent),
            (0xff0e0f12, 0xff15161a, 0xff434852, 0xffeceef2, 0xffffffff)
        );
        assert!(Spec::default().is_default_look());
        assert_eq!(workspace_colour(&Spec::default()), 0xff0e0f12);
        let themes = built_in_themes();
        assert!(themes.len() >= 5 && themes[0].accent == DEFAULT_ACCENT && themes[0].background == DEFAULT_BACKGROUND);
    }

    #[test]
    fn theme162_derived_palettes_keep_relations_and_contrast() {
        let navy = derive_palette(0xff3d8bfd, 0xff12161d);
        assert_eq!(navy.bg1, 0xff12161d);
        assert_eq!(navy.bg0, 0xff0b0f15);
        assert_eq!(navy.bg2, 0xff181d25);
        assert_eq!(navy.accent, 0xff3d8bfd);
        assert_eq!(navy.selection_fill, 0x2e3d8bfd);
        assert!(relative_luminance(navy.accent_hover) > relative_luminance(navy.accent));
        assert!(relative_luminance(navy.accent_pressed) < relative_luminance(navy.accent));

        for t in built_in_themes() {
            let p = derive_palette(t.accent, t.background);
            assert!(contrast_ratio(p.text_primary, p.bg2) >= 7.0);
            assert!(contrast_ratio(p.on_accent, p.accent) >= 3.0);
        }

        assert_eq!(derive_palette(0xfff5e663, DEFAULT_BACKGROUND).on_accent, 0xff111214);
        let light = derive_palette(DEFAULT_ACCENT, 0xffe8e8ec);
        assert!(contrast_ratio(light.text_primary, light.bg2) >= 7.0);
        assert!(relative_luminance(light.bg3) < relative_luminance(light.bg1));
        let grey = derive_palette(DEFAULT_ACCENT, 0xff6a6a6a);
        assert!(contrast_ratio(grey.text_primary, grey.bg2) >= 4.5);
    }

    #[test]
    fn theme162_hex_and_fit_ids() {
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

        for fit in [
            ImageFit::Fill,
            ImageFit::Fit,
            ImageFit::Stretch,
            ImageFit::Tile,
            ImageFit::Centre,
        ] {
            assert_eq!(image_fit_from_id(image_fit_id(fit)), fit);
        }
        assert_eq!(image_fit_from_id("center"), ImageFit::Centre);
        assert_eq!(image_fit_from_id("bogus"), ImageFit::Fill);
        assert_eq!(readable_text_on(0xff000000), 0xffffffff);
        assert_eq!(readable_text_on(0xffffffff), 0xff111214);
    }

    #[test]
    fn g1menus190je_button_look_and_contrast() {
        let p = default_palette();
        let alpha = |c: u32| (c >> 24) as i32;

        let l = button_look(&p, ButtonKind::Secondary, false, 0.0, false, true);
        assert_eq!((l.fill, l.edge, l.content), (p.bg4, p.outline, p.text_primary));
        assert_eq!(button_look(&p, ButtonKind::Secondary, false, 1.0, false, true).fill, p.bg5);
        assert_eq!(button_look(&p, ButtonKind::Secondary, false, 0.0, true, true).fill, p.bg0);

        let l = button_look(&p, ButtonKind::Secondary, true, 0.0, false, true);
        assert!(contrast_ratio(l.content, l.fill) >= TEXT_CONTRAST_FLOOR);
        assert_eq!(
            button_look(&p, ButtonKind::Secondary, true, 0.0, true, true).fill,
            p.accent_pressed
        );

        assert_eq!(
            button_look(&p, ButtonKind::Secondary, true, 0.0, false, true).fill,
            DEFAULT_ACCENT_TEXT_FILL
        );
        assert_eq!(
            button_look(&p, ButtonKind::Secondary, true, 1.0, false, true).fill,
            DEFAULT_ACCENT_TEXT_FILL
        );
        assert!(contrast_ratio(p.on_accent, DEFAULT_ACCENT_TEXT_FILL) >= ACCENT_TEXT_CONTRAST_FLOOR);
        assert!(
            contrast_ratio(
                p.on_accent,
                button_look(&p, ButtonKind::Secondary, true, 0.0, true, true).fill
            ) >= ACCENT_TEXT_CONTRAST_FLOOR
        );
        assert_eq!(
            button_look(&p, ButtonKind::FlatToggle, true, 0.0, false, true).fill,
            p.accent
        );

        let other = derive_palette(0xffff8c42, DEFAULT_BACKGROUND);
        assert!(contrast_ratio(other.on_accent, accent_text_fill(&other)) >= ACCENT_TEXT_CONTRAST_FLOOR);

        let l = button_look(&p, ButtonKind::FlatMomentary, false, 0.0, false, true);
        assert_eq!((alpha(l.fill), alpha(l.edge)), (0, 0));
        let l = button_look(&p, ButtonKind::FlatMomentary, false, 1.0, false, true);
        assert_eq!(l.fill & 0x00ffffff, p.bg5 & 0x00ffffff);
        assert_eq!(alpha(l.fill), 255);
        assert_eq!(l.content, p.text_primary);

        let l = button_look(&p, ButtonKind::FlatToggle, false, 1.0, false, true);
        assert_eq!(alpha(l.fill), 0);
        assert_eq!(l.edge & 0x00ffffff, p.accent & 0x00ffffff);
        assert!(alpha(l.edge) > 0);
        assert_eq!(l.content, p.accent_hover);

        let l = button_look(&p, ButtonKind::FlatToggle, false, 0.0, true, true);
        assert_eq!(l.fill & 0x00ffffff, p.accent_muted & 0x00ffffff);
        assert_eq!(l.edge & 0x00ffffff, p.accent & 0x00ffffff);
        assert_eq!(alpha(l.edge), 255);
        assert_eq!(
            button_look(&p, ButtonKind::FlatToggle, true, 0.0, false, true).fill,
            p.accent
        );

        for kind in [
            ButtonKind::Secondary,
            ButtonKind::FlatMomentary,
            ButtonKind::FlatToggle,
        ] {
            let d = button_look(&p, kind, false, 1.0, false, false);
            assert_eq!(d.content, p.text_disabled);
            assert_eq!(d, button_look(&p, kind, false, 0.0, false, false));
        }
        assert_eq!(
            alpha(button_look(&p, ButtonKind::Secondary, false, 0.0, false, false).fill),
            128
        );
    }

    #[test]
    fn g1menus190je_grid_intensity_menus_and_tall_break() {
        let p = default_palette();
        assert_eq!(with_grid_intensity(p, 1.0), p);
        assert_eq!(palette_for(&Spec::default()), p);
        let strong = with_grid_intensity(p, 1.5);
        let soft = with_grid_intensity(p, 0.6);
        assert!(contrast_ratio(strong.grid_beat, p.row_white) > contrast_ratio(p.grid_beat, p.row_white));
        assert!(contrast_ratio(soft.grid_beat, p.row_white) < contrast_ratio(p.grid_beat, p.row_white));
        assert!(contrast_ratio(strong.grid_bar, p.row_white) > contrast_ratio(p.grid_bar, p.row_white));
        assert_eq!(
            with_grid_intensity(p, 9.0),
            with_grid_intensity(p, GRID_INTENSITY_MAX)
        );
        assert_eq!((strong.bg3, strong.text_primary), (p.bg3, p.text_primary));
        let spec = Spec {
            grid_intensity: 1.5,
            ..Spec::default()
        };
        assert_eq!(palette_for(&spec), strong);

        let m = menu_colours(&p, MenuStyle::LynxDark);
        assert_eq!((m.background, m.band), (p.bg3, 0xff2d3139));
        assert!(contrast_ratio(m.text, m.background) >= TEXT_CONTRAST_FLOOR);
        assert!(contrast_ratio(m.shortcut, m.background) >= TEXT_CONTRAST_FLOOR);
        assert!(contrast_ratio(m.disabled, m.background) >= DISABLED_CONTRAST_FLOOR);
        assert!(contrast_ratio(m.hover_text, m.hover) >= TEXT_CONTRAST_FLOOR);
        assert!(contrast_ratio(m.band_text, m.band) >= TEXT_CONTRAST_FLOOR);

        assert_eq!(
            menu_style_from_id(menu_style_id(MenuStyle::FlClassic)),
            MenuStyle::FlClassic
        );
        assert_eq!(menu_style_from_id("lynx"), MenuStyle::LynxDark);
        assert_eq!(menu_style_from_id("bogus"), MenuStyle::LynxDark);
        let fl = menu_colours(&p, MenuStyle::FlClassic);
        assert_eq!(
            (fl.background, fl.text, fl.band, fl.hover),
            (0xffbbc4c9, 0xff0f1f29, 0xff919ca4, 0xff5e6c75)
        );
        assert!(contrast_ratio(fl.text, fl.background) >= TEXT_CONTRAST_FLOOR);
        assert!(contrast_ratio(fl.shortcut, fl.background) >= TEXT_CONTRAST_FLOOR);
        assert!(contrast_ratio(fl.disabled, fl.background) >= DISABLED_CONTRAST_FLOOR);
        assert!(contrast_ratio(fl.hover_text, fl.hover) >= TEXT_CONTRAST_FLOOR);
        assert!(contrast_ratio(fl.band_text, fl.band) >= TEXT_CONTRAST_FLOOR);
        assert_eq!(Spec::default().menu_style, MenuStyle::LynxDark);

        let item = MenuRow { height: 21, separator: false, header: false };
        let sep = MenuRow { height: 5, separator: true, header: false };
        let head = MenuRow { height: 17, separator: false, header: true };
        assert_eq!(tall_menu_break(&vec![item; 10], 756), -1);

        let mut rows = Vec::new();
        for _ in 0..6 {
            rows.push(head);
            rows.extend(std::iter::repeat_n(item, 10));
        }
        let at = tall_menu_break(&rows, 756);
        assert_eq!(at, 32);
        assert!(rows[(at + 1) as usize].header);

        rows.clear();
        for group in 0..4 {
            rows.extend(std::iter::repeat_n(item, 12));
            if group < 3 {
                rows.push(sep);
            }
        }
        let at_sep = tall_menu_break(&rows, 756);
        assert_eq!(at_sep, 25);
        assert!(rows[at_sep as usize].separator);

        assert_eq!(tall_menu_break(&vec![item; 60], 756), -1);

        rows.clear();
        rows.push(head);
        rows.extend(std::iter::repeat_n(item, 100));
        rows.push(head);
        rows.extend(std::iter::repeat_n(item, 100));
        assert_eq!(tall_menu_break(&rows, 756), -1);
    }

    #[test]
    fn polish190jp_adjustments_and_dots() {
        assert_eq!(with_adjustments(default_palette(), &Spec::default()), default_palette());
        assert_eq!(adjusted_palette(&Spec::default()), default_palette());
        for t in built_in_themes() {
            assert_eq!(adjusted_palette(&t), derive_palette(t.accent, t.background));
        }
        let def = Spec::default();
        assert!(def.is_default_look() && !def.has_adjustments() && !def.has_dots());

        let base = default_palette();
        let spec = Spec { brightness: 1.0, ..Spec::default() };
        let bright = adjusted_palette(&spec);
        assert!(relative_luminance(bright.bg1) > relative_luminance(base.bg1));
        assert!(relative_luminance(bright.bg4) > relative_luminance(base.bg4));
        assert_eq!((bright.accent, bright.accent_hover, bright.on_accent), (base.accent, base.accent_hover, base.on_accent));
        assert!(!spec.is_default_look() && spec.has_adjustments());

        let dark_spec = Spec { brightness: -1.0, ..Spec::default() };
        assert!(relative_luminance(adjusted_palette(&dark_spec).bg2) < relative_luminance(base.bg2));

        let spread = adjusted_palette(&Spec { contrast: 1.0, ..Spec::default() });
        assert!(contrast_ratio(spread.bg0, spread.bg6) > contrast_ratio(base.bg0, base.bg6));
        let flat = adjusted_palette(&Spec { contrast: -1.0, ..Spec::default() });
        assert!(contrast_ratio(flat.bg0, flat.bg6) < contrast_ratio(base.bg0, base.bg6));

        let text_hi = adjusted_palette(&Spec { text: 1.0, ..Spec::default() });
        assert!(contrast_ratio(text_hi.text_secondary, base.bg2) > contrast_ratio(base.text_secondary, base.bg2));
        let text_lo = adjusted_palette(&Spec { text: -1.0, ..Spec::default() });
        assert!(contrast_ratio(text_lo.text_primary, base.bg2) < contrast_ratio(base.text_primary, base.bg2));

        let tinted = adjusted_palette(&Spec { hue: 180.0, saturation: 1.0, ..Spec::default() });
        assert_ne!(tinted.bg2, base.bg2);
        assert_eq!(tinted.accent, base.accent);
        assert_ne!(red(tinted.bg3) - blue(tinted.bg3), red(base.bg3) - blue(base.bg3));

        let mut dot_spec = Spec::default();
        dot_spec.dots[Dot::Highlight as usize] = 0xff30a5ff;
        dot_spec.dots[Dot::Selection as usize] = 0xff00ff00;
        dot_spec.dots[Dot::Text as usize] = 0xffffffff;
        dot_spec.dots[Dot::Mute as usize] = 0xff808080;
        let dp = adjusted_palette(&dot_spec);
        assert_eq!((dp.accent_hover, dp.text_primary, dp.text_disabled), (0xff30a5ff, 0xffffffff, 0xff808080));
        assert_eq!(dp.selection_fill, 0x2e00ff00);
        assert_eq!(dp.accent, DEFAULT_ACCENT);
        assert!(dot_spec.has_dots() && !dot_spec.is_default_look());
        assert_eq!(dot_id(Dot::Selection), "selection");
        assert_eq!(dot_id(Dot::Text), "text");
        assert_eq!(DOT_COUNT, 9);
        assert_eq!(dot_id(Dot::Tracks), "tracks");
    }

    #[test]
    fn rack170a_lit_step_colours() {
        for bg in [0xff1c1e23, 0xfff2f3f5] {
            let p = derive_palette(0xffe5383b, bg);
            assert_eq!(lit_step_colour(0, &p), p.accent);
            for colour in [
                0xffe5383b, 0xff2fbf71, 0xff3d8bfd, 0xff202020, 0xffeeeeee, 0xff5c1f24, 0xfff0a020,
            ] {
                let lit = lit_step_colour(colour, &p);
                assert!(contrast_ratio(lit, p.step_off) >= MIN_LIT_STEP_CONTRAST);
                assert!(contrast_ratio(lit, p.step_off_alt) >= MIN_LIT_STEP_CONTRAST);
            }
        }
        assert_eq!(lit_step_colour(0xff2fbf71, &default_palette()), 0xff2fbf71);
    }

    #[test]
    fn issue238_presets_give_tracks_a_muted_accent() {
        let lynx_look = Spec::default();
        assert_eq!(default_track_colour(&lynx_look), FL_TRACK_GREY);
        let grey_v = to_hsv(FL_TRACK_GREY).v;
        let mut tinted = 0usize;
        let themes = built_in_themes();
        for preset in &themes {
            let c = default_track_colour(preset);
            if preset.accent == DEFAULT_ACCENT {
                assert_eq!(c, FL_TRACK_GREY);
                continue;
            }
            tinted += 1;
            let hsv = to_hsv(c);
            assert_ne!(c, FL_TRACK_GREY);
            assert!(hsv.s <= 0.36);
            assert!((hsv.v - grey_v - 0.03).abs() < 0.01);
            assert!(contrast_ratio(0xffffffff, c) >= 4.5);
            if to_hsv(preset.accent).s > 0.3 {
                assert!(contrast_ratio(c, FL_TRACK_GREY) < 1.3);
                assert_eq!(muted_accent(preset.accent), c);
            }
            let off = Spec { tracks_from_accent: false, ..preset.clone() };
            assert_eq!(default_track_colour(&off), FL_TRACK_GREY);
            let mut dot = preset.clone();
            dot.dots[Dot::Tracks as usize] = 0xff102030;
            assert_eq!(default_track_colour(&dot), 0xff102030);
        }
        assert_eq!(tinted, themes.len() - 1);
        let amber = muted_accent(0xfff0a020);
        let ocean = muted_accent(0xff3d8bfd);
        assert!(red(amber) > blue(amber) && blue(ocean) > red(ocean));
    }
}
