//! Colours, metrics and fonts shared by every FerroLink screen (tasks T-017, T-034).
//!
//! `apply` installs the platform's system font and one light and one dark style on an egui
//! context. All platform values are pure functions of [`Platform`], so every platform is
//! tested on every OS. See `docs/design/ui-guidelines.md`.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use egui::epaint::text::VariationCoords;
use egui::text::{FontData, FontDefinitions};
use egui::{
    Color32, Context, CornerRadius, FontFamily, FontId, Id, Shadow, Stroke, Style, TextStyle,
    Visuals,
};
use ferrolink_core::store::Theme;

/// Accent colour for the light theme: selection, links, primary emphasis.
pub const ACCENT: Color32 = palette(false).accent;
/// Success colour for the light theme.
pub const SUCCESS: Color32 = palette(false).success;
/// Warning colour for the light theme.
pub const WARNING: Color32 = palette(false).warning;
/// Danger colour for the light theme.
pub const DANGER: Color32 = palette(false).danger;

/// Corner radius of controls on this platform.
pub const ROUNDING: u8 = metrics(Platform::current()).radius;
/// Body and button text size in points on this platform.
pub const BODY_SIZE: f32 = metrics(Platform::current()).body;
/// Heading text size in points on this platform.
pub const HEADING_SIZE: f32 = metrics(Platform::current()).heading;
/// Small text size in points, for captions and keyboard hints.
pub const SMALL_SIZE: f32 = metrics(Platform::current()).small;

/// Name of the font family for headings. Bound by `apply`; use [`heading_font`].
const SEMIBOLD_FAMILY: &str = "ferrolink-semibold";
const SYSTEM_FONT: &str = "ferrolink-system";
const SYSTEM_FONT_SEMIBOLD: &str = "ferrolink-system-semibold";

/// The look a screen follows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Platform {
    /// macOS conventions.
    MacOs,
    /// Windows 11 conventions.
    Windows,
    /// The neutral set.
    Linux,
}

impl Platform {
    /// Every platform, for tests.
    pub const ALL: [Self; 3] = [Self::MacOs, Self::Windows, Self::Linux];

    /// The platform this binary was built for.
    pub const fn current() -> Self {
        if cfg!(target_os = "macos") {
            Self::MacOs
        } else if cfg!(windows) {
            Self::Windows
        } else {
            Self::Linux
        }
    }
}

/// Sizes of one platform, in points.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Metrics {
    /// Body and button text.
    pub body: f32,
    /// Section headings (drawn semibold where the system font allows it).
    pub heading: f32,
    /// Captions and keyboard hints.
    pub small: f32,
    /// Height of buttons, inputs and other controls.
    pub control_height: f32,
    /// Corner radius of controls.
    pub radius: u8,
    /// Corner radius of menus, popups, dialogs and toasts.
    pub overlay_radius: u8,
    /// Padding inside buttons and inputs.
    pub button_padding: egui::Vec2,
    /// Gap between widgets.
    pub item_spacing: egui::Vec2,
    /// Side of a checkbox or radio button.
    pub icon_width: f32,
    /// Minimum width of a dialog button.
    pub button_min_width: f32,
    /// Extra space above a section heading.
    pub section_space: f32,
}

/// Returns the sizes of `platform`.
pub const fn metrics(platform: Platform) -> Metrics {
    match platform {
        Platform::MacOs => Metrics {
            body: 15.0,
            heading: 17.0,
            small: 13.0,
            control_height: 28.0,
            radius: 6,
            overlay_radius: 10,
            button_padding: egui::vec2(10.0, 4.0),
            item_spacing: egui::vec2(8.0, 8.0),
            icon_width: 16.0,
            button_min_width: 72.0,
            section_space: 12.0,
        },
        Platform::Windows => Metrics {
            body: 16.0,
            heading: 18.0,
            small: 13.0,
            control_height: 34.0,
            radius: 4,
            overlay_radius: 8,
            button_padding: egui::vec2(12.0, 6.0),
            item_spacing: egui::vec2(8.0, 8.0),
            icon_width: 20.0,
            button_min_width: 96.0,
            section_space: 16.0,
        },
        Platform::Linux => Metrics {
            body: 16.0,
            heading: 18.0,
            small: 13.0,
            control_height: 32.0,
            radius: 6,
            overlay_radius: 8,
            button_padding: egui::vec2(10.0, 5.0),
            item_spacing: egui::vec2(8.0, 8.0),
            icon_width: 16.0,
            button_min_width: 80.0,
            section_space: 14.0,
        },
    }
}

/// Colours of one theme. Text colours are meant for `background` and `surface`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Palette {
    /// Window and panel background.
    pub background: Color32,
    /// Raised surfaces: inputs, popups, inline bars.
    pub surface: Color32,
    /// Hairlines around inputs and frames.
    pub border: Color32,
    /// Primary text.
    pub text: Color32,
    /// Secondary text such as hints and captions.
    pub muted: Color32,
    /// Accent colour for text, icons and the focus ring.
    pub accent: Color32,
    /// Success colour.
    pub success: Color32,
    /// Warning colour.
    pub warning: Color32,
    /// Danger colour.
    pub danger: Color32,
    /// Fill of an ordinary button.
    pub control: Color32,
    /// Fill of the primary button and of selected items.
    pub accent_fill: Color32,
    /// Text on `accent_fill`.
    pub on_accent: Color32,
}

const fn rgb(value: u32) -> Color32 {
    let [_, r, g, b] = value.to_be_bytes();
    Color32::from_rgb(r, g, b)
}

/// Returns the palette for the dark or the light theme of this platform.
pub const fn palette(dark: bool) -> Palette {
    palette_for(Platform::current(), dark)
}

/// Returns the palette of `platform` for the dark or the light theme.
pub const fn palette_for(platform: Platform, dark: bool) -> Palette {
    // Order: background, surface, border, text, muted, accent, success, warning, danger,
    // control, accent_fill, on_accent.
    let c = match (platform, dark) {
        (Platform::MacOs, false) => [
            0xECECEC, 0xFFFFFF, 0xD1D1D3, 0x1D1D1F, 0x5C5C61, 0x0060C9, 0x1C6B30, 0x805000,
            0xBF1D16, 0xFFFFFF, 0x0A6CDF, 0xFFFFFF,
        ],
        (Platform::MacOs, true) => [
            0x1E1E1E, 0x2A2A2C, 0x444447, 0xE6E6E8, 0xA1A1A6, 0x4DA3FF, 0x32D35B, 0xFFB340,
            0xFF8A83, 0x39393C, 0x0A6CDF, 0xFFFFFF,
        ],
        (Platform::Windows, false) => [
            0xF3F3F3, 0xFFFFFF, 0xDCDCDC, 0x1A1A1A, 0x5D5D5D, 0x005FB8, 0x0E700E, 0x855000,
            0xB3261B, 0xFDFDFD, 0x005FB8, 0xFFFFFF,
        ],
        (Platform::Windows, true) => [
            0x202020, 0x2B2B2B, 0x434343, 0xFFFFFF, 0xC5C5C5, 0x60CDFF, 0x6CCB5F, 0xFCE100,
            0xFF99A4, 0x363636, 0x60CDFF, 0x000000,
        ],
        (Platform::Linux, false) => [
            0xF6F5F4, 0xFFFFFF, 0xD3CFCA, 0x1F1F1F, 0x57555C, 0x1A5FB4, 0x1B6B33, 0x805000,
            0xB01A22, 0xFFFFFF, 0x1C64C4, 0xFFFFFF,
        ],
        (Platform::Linux, true) => [
            0x242424, 0x303030, 0x4A4A4A, 0xEEEEEE, 0xB0B0B0, 0x78AEED, 0x57D284, 0xF5C211,
            0xFF8A80, 0x393939, 0x1C64C4, 0xFFFFFF,
        ],
    };
    Palette {
        background: rgb(c[0]),
        surface: rgb(c[1]),
        border: rgb(c[2]),
        text: rgb(c[3]),
        muted: rgb(c[4]),
        accent: rgb(c[5]),
        success: rgb(c[6]),
        warning: rgb(c[7]),
        danger: rgb(c[8]),
        control: rgb(c[9]),
        accent_fill: rgb(c[10]),
        on_accent: rgb(c[11]),
    }
}

/// Blends `percent` of `colour` over `base`; the result is opaque.
pub(crate) fn mix(colour: Color32, base: Color32, percent: u8) -> Color32 {
    let share = f32::from(percent.min(100)) / 100.0;
    let blend = |c: u8, b: u8| {
        let v = share * f32::from(c) + (1.0 - share) * f32::from(b);
        v.round().clamp(0.0, 255.0) as u8
    };
    Color32::from_rgb(
        blend(colour.r(), base.r()),
        blend(colour.g(), base.g()),
        blend(colour.b(), base.b()),
    )
}

/// Installs the FerroLink style on `ctx`. `Theme::System` follows the operating system.
pub fn apply(ctx: &Context, theme: Theme) {
    install_fonts(ctx);
    crate::widgets::install_focus_ring(ctx);
    ctx.set_theme(preference(theme));
    let platform = Platform::current();
    for (which, dark) in [(egui::Theme::Dark, true), (egui::Theme::Light, false)] {
        ctx.set_style_of(which, styled(ctx, which, platform, dark));
    }
}

/// The font for section headings: semibold if `apply` has installed the fonts.
pub(crate) fn heading_font(ui: &egui::Ui) -> FontId {
    let family = FontFamily::Name(SEMIBOLD_FAMILY.into());
    let bound = ui.fonts(|f| f.definitions().families.contains_key(&family));
    let family = if bound {
        family
    } else {
        FontFamily::Proportional
    };
    FontId::new(HEADING_SIZE, family)
}

/// Loads the system font once per context; reading it again each frame would be slow.
fn install_fonts(ctx: &Context) {
    let flag = Id::unique("ferrolink-fonts-installed");
    if ctx.data(|d| d.get_temp::<bool>(flag)).unwrap_or(false) {
        return;
    }
    let windows_dir =
        std::env::var_os("SystemRoot").map_or_else(|| PathBuf::from(r"C:\Windows"), PathBuf::from);
    let fonts = font_definitions(Platform::current(), &windows_dir, &|p| std::fs::read(p));
    ctx.set_fonts(fonts);
    ctx.data_mut(|d| d.insert_temp(flag, true));
}

/// Where the system font of a platform lives, and how to get its two weights.
struct SystemFont {
    regular: PathBuf,
    semibold: PathBuf,
    /// Variation axes for regular and semibold, for variable fonts.
    regular_axes: &'static [(&'static str, f32)],
    semibold_axes: &'static [(&'static str, f32)],
    hinting: Option<bool>,
}

/// The system font of `platform`, or `None` where the built-in fonts are used.
fn system_font(platform: Platform, windows_dir: &Path) -> Option<SystemFont> {
    match platform {
        // One variable file. `opsz` 17 is the "text" optical size; the default is for titles.
        Platform::MacOs => Some(SystemFont {
            regular: PathBuf::from("/System/Library/Fonts/SFNS.ttf"),
            semibold: PathBuf::from("/System/Library/Fonts/SFNS.ttf"),
            regular_axes: &[("opsz", 17.0), ("wght", 400.0)],
            semibold_axes: &[("opsz", 17.0), ("wght", 600.0)],
            hinting: Some(false),
        }),
        Platform::Windows => Some(SystemFont {
            regular: windows_dir.join("Fonts").join("segoeui.ttf"),
            semibold: windows_dir.join("Fonts").join("seguisb.ttf"),
            regular_axes: &[],
            semibold_axes: &[],
            hinting: None,
        }),
        Platform::Linux => None,
    }
}

/// The built-in fonts, with the system font of `platform` in front where `read` delivers a
/// usable one. The heading family is always bound, so a missing font never panics.
fn font_definitions(
    platform: Platform,
    windows_dir: &Path,
    read: &dyn Fn(&Path) -> io::Result<Vec<u8>>,
) -> FontDefinitions {
    let mut fonts = FontDefinitions::default();
    let fallback = fonts
        .families
        .get(&FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();
    let mut semibold = fallback;
    if let Some(system) = system_font(platform, windows_dir) {
        if let Some(bytes) = read_font(&system.regular, read) {
            let regular = font_data(bytes, system.regular_axes, system.hinting);
            // The same file needs no second copy in memory.
            let bold = if system.semibold == system.regular {
                Some(FontData::from_blob(Arc::clone(&regular.font), 0))
            } else {
                read_font(&system.semibold, read).map(|b| font_data(b, &[], None))
            };
            let bold = bold.map_or_else(
                || regular.clone(),
                |b| b.tweak(tweak(system.semibold_axes, system.hinting)),
            );
            fonts
                .font_data
                .insert(SYSTEM_FONT.into(), Arc::new(regular));
            fonts
                .font_data
                .insert(SYSTEM_FONT_SEMIBOLD.into(), Arc::new(bold));
            fonts
                .families
                .entry(FontFamily::Proportional)
                .or_default()
                .insert(0, SYSTEM_FONT.into());
            semibold.insert(0, SYSTEM_FONT_SEMIBOLD.into());
        }
    }
    fonts
        .families
        .insert(FontFamily::Name(SEMIBOLD_FAMILY.into()), semibold);
    fonts
}

fn font_data(bytes: Vec<u8>, axes: &[(&str, f32)], hinting: Option<bool>) -> FontData {
    FontData::from_owned(bytes).tweak(tweak(axes, hinting))
}

fn tweak(axes: &[(&str, f32)], hinting: Option<bool>) -> egui::epaint::text::FontTweak {
    egui::epaint::text::FontTweak {
        coords: VariationCoords::new(axes.iter().copied()),
        hinting,
        ..Default::default()
    }
}

/// Reads a font file. egui panics on a broken one, so it is checked first.
fn read_font(path: &Path, read: &dyn Fn(&Path) -> io::Result<Vec<u8>>) -> Option<Vec<u8>> {
    match read(path) {
        Ok(bytes) if is_usable_font(&bytes) => Some(bytes),
        Ok(_) => {
            tracing::warn!("system font {} is not a usable font file", path.display());
            None
        }
        Err(error) => {
            tracing::warn!("cannot read system font {}: {error}", path.display());
            None
        }
    }
}

/// True for a TrueType or OpenType file whose tables lie inside the file, include the ones
/// text layout needs, and whose `head` table has a sane size and units per em. This catches
/// missing and truncated files, not every crafted one.
fn is_usable_font(bytes: &[u8]) -> bool {
    let be16 = |at: usize| {
        let b = bytes.get(at..at + 2)?;
        Some(u16::from_be_bytes([b[0], b[1]]))
    };
    let be32 = |at: usize| {
        let b = bytes.get(at..at + 4)?;
        Some(u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    };
    if !matches!(be32(0), Some(0x0001_0000 | 0x4F54_544F)) {
        return false;
    }
    let mut needed = vec![*b"cmap", *b"head", *b"hhea", *b"hmtx", *b"maxp"];
    for index in 0..usize::from(be16(4).unwrap_or(0)) {
        let record = 12 + index * 16;
        let (Some(tag), Some(offset), Some(length)) =
            (be32(record), be32(record + 8), be32(record + 12))
        else {
            return false;
        };
        if u64::from(offset) + u64::from(length) > bytes.len() as u64 {
            return false;
        }
        // egui divides by units per em; OpenType allows 16 to 16384.
        if tag.to_be_bytes() == *b"head" {
            let units_per_em = be16(offset as usize + 18).unwrap_or(0);
            if length < 54 || !(16..=16384).contains(&units_per_em) {
                return false;
            }
        }
        needed.retain(|n| *n != tag.to_be_bytes());
    }
    needed.is_empty()
}

/// Copies the egui style of `which` and applies FerroLink's visuals, spacing and text sizes.
fn styled(ctx: &Context, which: egui::Theme, platform: Platform, dark: bool) -> Style {
    let mut style: Style = (*ctx.style_of(which)).clone();
    let m = metrics(platform);
    style.visuals = if dark {
        Visuals::dark()
    } else {
        Visuals::light()
    };
    apply_visuals(&mut style.visuals, palette_for(platform, dark), m);
    style.spacing.item_spacing = m.item_spacing;
    style.spacing.button_padding = m.button_padding;
    style.spacing.interact_size = egui::vec2(40.0, m.control_height);
    style.spacing.icon_width = m.icon_width;
    style.spacing.icon_width_inner = m.icon_width * 0.6;
    style.spacing.icon_spacing = 6.0;
    // Native apps do not let the pointer select captions and headings.
    style.interaction.selectable_labels = false;
    for (text_style, size) in [
        (TextStyle::Body, m.body),
        (TextStyle::Button, m.body),
        (TextStyle::Heading, m.heading),
        (TextStyle::Small, m.small),
    ] {
        style
            .text_styles
            .insert(text_style, FontId::proportional(size));
    }
    style
}

/// Maps the store's theme choice to egui's preference.
fn preference(theme: Theme) -> egui::ThemePreference {
    match theme {
        Theme::System => egui::ThemePreference::System,
        Theme::Light => egui::ThemePreference::Light,
        Theme::Dark => egui::ThemePreference::Dark,
    }
}

/// Writes the palette, corner radii and shadows into `visuals`.
fn apply_visuals(visuals: &mut Visuals, p: Palette, m: Metrics) {
    // Text colour comes from the widget states, not from `override_text_color`, which would
    // also recolour selected widgets whose text sits on the accent fill.
    visuals.hyperlink_color = p.accent;
    visuals.weak_text_color = Some(p.muted);
    visuals.panel_fill = p.background;
    visuals.window_fill = p.surface;
    visuals.faint_bg_color = p.surface;
    visuals.extreme_bg_color = p.surface;
    visuals.window_stroke = Stroke::new(1.0, p.border);
    visuals.window_corner_radius = CornerRadius::same(m.overlay_radius);
    visuals.menu_corner_radius = CornerRadius::same(m.overlay_radius);
    let shadow = Shadow {
        offset: [0, 6],
        blur: 20,
        spread: 0,
        color: Color32::from_black_alpha(if visuals.dark_mode { 110 } else { 45 }),
    };
    visuals.window_shadow = shadow;
    visuals.popup_shadow = shadow;
    visuals.selection.bg_fill = p.accent_fill;
    visuals.selection.stroke = Stroke::new(1.0, p.on_accent);
    visuals.warn_fg_color = p.warning;
    visuals.error_fg_color = p.danger;

    let radius = CornerRadius::same(m.radius);
    let w = &mut visuals.widgets;
    for (state, fill) in [
        (&mut w.noninteractive, p.surface),
        (&mut w.inactive, p.control),
        (&mut w.hovered, mix(p.text, p.control, 6)),
        (&mut w.active, mix(p.text, p.control, 14)),
        (&mut w.open, mix(p.text, p.control, 6)),
    ] {
        state.corner_radius = radius;
        state.fg_stroke = Stroke::new(1.0, p.text);
        state.bg_stroke = Stroke::new(1.0, p.border);
        state.bg_fill = fill;
        state.weak_bg_fill = fill;
        // Widgets must not grow or move when hovered or focused.
        state.expansion = 0.0;
    }
}

/// WCAG 2.x contrast ratio between two opaque colours, from 1.0 to 21.0.
pub fn contrast_ratio(a: Color32, b: Color32) -> f64 {
    let (la, lb) = (relative_luminance(a), relative_luminance(b));
    let (hi, lo) = if la > lb { (la, lb) } else { (lb, la) };
    (hi + 0.05) / (lo + 0.05)
}

/// WCAG relative luminance of an sRGB colour.
fn relative_luminance(c: Color32) -> f64 {
    let lin = |v: u8| {
        let v = f64::from(v) / 255.0;
        if v <= 0.03928 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * lin(c.r()) + 0.7152 * lin(c.g()) + 0.0722 * lin(c.b())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_contrast(what: &str, fg: Color32, bg: Color32, minimum: f64) {
        let ratio = contrast_ratio(fg, bg);
        assert!(
            ratio >= minimum,
            "{what} has contrast {ratio:.2}, need {minimum}"
        );
    }

    #[test]
    fn palette_contrast_ok() {
        for (platform, dark) in Platform::ALL
            .into_iter()
            .flat_map(|p| [(p, false), (p, true)])
        {
            let p = palette_for(platform, dark);
            let name = format!("{platform:?} dark={dark}");
            for (fg_name, fg) in [
                ("text", p.text),
                ("muted", p.muted),
                ("accent", p.accent),
                ("success", p.success),
                ("warning", p.warning),
                ("danger", p.danger),
            ] {
                for bg in [p.background, p.surface] {
                    assert_contrast(&format!("{name} {fg_name}"), fg, bg, 4.5);
                }
                assert_contrast(
                    &format!("{name} {fg_name} on tint"),
                    p.text,
                    mix(fg, p.surface, 10),
                    4.5,
                );
            }
            assert_contrast(
                &format!("{name} on_accent"),
                p.on_accent,
                p.accent_fill,
                4.5,
            );
            assert_contrast(&format!("{name} button"), p.text, p.control, 4.5);
            let fills = crate::widgets::destructive_fills(&p);
            for (state, fill) in ["rest", "hovered", "focused or pressed"].iter().zip(fills) {
                let what = format!("{name} danger button {state}");
                assert_contrast(&what, p.danger, fill, 4.5);
            }
            // WCAG 1.4.11: the focus ring against what it is drawn on.
            assert_contrast(&format!("{name} ring"), p.accent, p.background, 3.0);
        }
    }

    #[test]
    fn metrics_follow_each_platform() {
        let [mac, win, linux] = Platform::ALL.map(metrics);
        assert_eq!(
            (mac.body, mac.control_height, mac.radius, mac.overlay_radius),
            (15.0, 28.0, 6, 10)
        );
        assert_eq!(
            (win.body, win.control_height, win.radius, win.overlay_radius),
            (16.0, 34.0, 4, 8)
        );
        assert_eq!(
            (linux.body, linux.control_height, linux.radius),
            (16.0, 32.0, 6)
        );
        for m in [mac, win, linux] {
            assert!(m.small >= 11.0);
        }
    }

    #[test]
    fn contrast_ratio_of_black_and_white_is_21() {
        let ratio = contrast_ratio(Color32::BLACK, Color32::WHITE);
        assert!((ratio - 21.0).abs() < 1e-9, "got {ratio}");
    }

    #[test]
    fn apply_sets_spacing_and_fonts_for_both_themes() {
        let ctx = Context::default();
        apply(&ctx, Theme::Dark);
        let m = metrics(Platform::current());
        for which in [egui::Theme::Light, egui::Theme::Dark] {
            let style = ctx.style_of(which);
            assert_eq!(style.spacing.item_spacing, m.item_spacing);
            assert_eq!(style.spacing.button_padding, m.button_padding);
            assert_eq!(style.spacing.interact_size.y, m.control_height);
            assert_eq!(style.text_styles[&TextStyle::Body].size, BODY_SIZE);
            assert_eq!(style.text_styles[&TextStyle::Heading].size, HEADING_SIZE);
        }
        assert!(ctx.style_of(egui::Theme::Dark).visuals.dark_mode);
        assert!(!ctx.style_of(egui::Theme::Light).visuals.dark_mode);
    }

    #[test]
    fn theme_preference_maps_each_choice() {
        assert_eq!(preference(Theme::System), egui::ThemePreference::System);
        assert_eq!(preference(Theme::Light), egui::ThemePreference::Light);
        assert_eq!(preference(Theme::Dark), egui::ThemePreference::Dark);
        let ctx = Context::default();
        apply(&ctx, Theme::Light);
        assert_eq!(
            ctx.options(|o| o.theme_preference),
            egui::ThemePreference::Light
        );
    }

    #[test]
    fn selected_text_contrast_ok() {
        for which in [egui::Theme::Light, egui::Theme::Dark] {
            let ctx = Context::default();
            apply(&ctx, Theme::System);
            let style = ctx.style_of(which);
            let v = &style.visuals;
            // Selected widgets draw their text in `selection.stroke` on `selection.bg_fill`.
            let selected = v.selection.stroke.color;
            assert_contrast("selected", selected, v.selection.bg_fill, 4.5);
            for bg in [v.panel_fill, v.window_fill] {
                assert_contrast("text", v.text_color(), bg, 4.5);
                assert_contrast("inactive", v.widgets.inactive.fg_stroke.color, bg, 4.5);
            }
        }
    }

    /// Lays out text in every family, which panics on an unbound or broken font.
    fn draw_text(fonts: FontDefinitions) {
        let ctx = Context::default();
        ctx.set_fonts(fonts);
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            let font = heading_font(ui);
            ui.label(egui::RichText::new("Heading ⌘★").font(font));
            ui.label("Body");
        });
        output.textures_delta.clear();
    }

    /// The font with every byte of its `head` table set to zero.
    fn with_zeroed_head(mut bytes: Vec<u8>) -> Vec<u8> {
        let tables = usize::from(u16::from_be_bytes([bytes[4], bytes[5]]));
        let record = (0..tables)
            .map(|i| 12 + i * 16)
            .find(|&at| &bytes[at..at + 4] == b"head")
            .unwrap();
        let word = |at: usize| u32::from_be_bytes(bytes[at..at + 4].try_into().unwrap());
        let (offset, length) = (word(record + 8) as usize, word(record + 12) as usize);
        bytes[offset..offset + length].fill(0);
        bytes
    }

    #[test]
    fn missing_or_broken_system_font_falls_back() {
        let windows = Path::new("no-such-dir");
        type Read = dyn Fn(&Path) -> io::Result<Vec<u8>>;
        let missing: &Read = &|_| Err(io::Error::from(io::ErrorKind::NotFound));
        let garbage: &Read = &|_| Ok(b"not a font".to_vec());
        let truncated: &Read = &|_| {
            let mut bytes = vec![0, 1, 0, 0, 0, 1];
            bytes.resize(12, 0);
            Ok(bytes)
        };
        let builtin = FontDefinitions::default().font_data["Ubuntu-Light"]
            .bytes()
            .to_vec();
        let zeroed = with_zeroed_head(builtin);
        let broken_head: &Read = &move |_| Ok(zeroed.clone());
        for platform in Platform::ALL {
            for read in [missing, garbage, truncated, broken_head] {
                let fonts = font_definitions(platform, windows, read);
                assert!(!fonts.font_data.contains_key(SYSTEM_FONT));
                let semibold = FontFamily::Name(SEMIBOLD_FAMILY.into());
                assert_eq!(
                    fonts.families[&semibold],
                    fonts.families[&FontFamily::Proportional]
                );
                draw_text(fonts);
            }
        }
    }

    #[test]
    fn system_font_goes_first_and_keeps_the_fallbacks() {
        // Any usable font will do: take one of egui's own.
        let builtin = FontDefinitions::default();
        let bytes = builtin.font_data["Ubuntu-Light"].bytes().to_vec();
        assert!(is_usable_font(&bytes));
        let fonts = font_definitions(Platform::Windows, Path::new("w"), &|_| Ok(bytes.clone()));
        let proportional = &fonts.families[&FontFamily::Proportional];
        assert_eq!(proportional[0], SYSTEM_FONT);
        assert!(proportional.len() > 1, "built-in fallbacks are gone");
        let semibold = &fonts.families[&FontFamily::Name(SEMIBOLD_FAMILY.into())];
        assert_eq!(semibold[0], SYSTEM_FONT_SEMIBOLD);
        draw_text(fonts);
        assert!(system_font(Platform::Linux, Path::new("w")).is_none());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_font_has_the_shortcut_symbols() {
        let ctx = Context::default();
        apply(&ctx, Theme::System);
        let mut output = ctx.run_ui(egui::RawInput::default(), |_ui| {});
        output.textures_delta.clear();
        let font = FontId::proportional(SMALL_SIZE);
        for symbol in ['⌘', '⇧', '⌥'] {
            assert!(ctx.fonts_mut(|f| f.has_glyph(&font, symbol)), "{symbol}");
        }
    }

    #[cfg(any(target_os = "macos", windows))]
    #[test]
    fn this_machine_loads_its_system_font() {
        let windows = PathBuf::from(std::env::var_os("SystemRoot").unwrap_or_default());
        let fonts = font_definitions(Platform::current(), &windows, &|p| std::fs::read(p));
        assert!(fonts.font_data.contains_key(SYSTEM_FONT));
        draw_text(fonts);
    }
}
