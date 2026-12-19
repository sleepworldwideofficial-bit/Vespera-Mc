use egui::{Color32, Context, FontFamily, FontId, Rounding, Stroke, TextStyle, Visuals};
use serde::{Deserialize, Serialize};
use std::sync::{OnceLock, RwLock};

use crate::ui::i18n;

// ==================== 5 档统一字号规范 ====================

pub const FONT_TITLE: f32 = 20.0;
pub const FONT_SECTION: f32 = 14.5;
pub const FONT_BODY: f32 = 13.0;
pub const FONT_CAPTION: f32 = 11.5;
pub const FONT_BADGE: f32 = 10.5;

/// 可选强调色主题
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum AccentTheme {
    /// 暮光翡翠
    #[default]
    Emerald,
    /// 星夜暮紫
    Twilight,
    /// 深海极光
    Ocean,
    /// 琥珀余晖
    Amber,
    /// 绯樱晚霞
    Rose,
    /// 自定义 RGB
    Custom,
}

impl AccentTheme {
    pub fn display_name(self) -> &'static str {
        match self {
            AccentTheme::Emerald => i18n::tr("暮光翡翠", "Twilight Emerald"),
            AccentTheme::Twilight => i18n::tr("星夜暮紫", "Starlight Violet"),
            AccentTheme::Ocean => i18n::tr("深海极光", "Aurora Ocean"),
            AccentTheme::Amber => i18n::tr("琥珀余晖", "Amber Glow"),
            AccentTheme::Rose => i18n::tr("绯樱晚霞", "Sakura Dusk"),
            AccentTheme::Custom => i18n::tr("自定义配色", "Custom Color"),
        }
    }

    pub fn preview_rgb(self, custom_rgb: [u8; 3]) -> [u8; 3] {
        match self {
            AccentTheme::Emerald => [16, 185, 129],
            AccentTheme::Twilight => [139, 92, 246],
            AccentTheme::Ocean => [56, 189, 248],
            AccentTheme::Amber => [245, 158, 11],
            AccentTheme::Rose => [244, 63, 94],
            AccentTheme::Custom => custom_rgb,
        }
    }
}

/// 界面底色基调
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum SurfaceStyle {
    /// 深空炭黑（默认）
    #[default]
    Obsidian,
    /// 午夜深蓝
    Midnight,
    /// 极简冷灰
    Slate,
    /// 象牙清雅（亮色）
    Porcelain,
}

impl SurfaceStyle {
    pub fn display_name(self) -> &'static str {
        match self {
            SurfaceStyle::Obsidian => i18n::tr("深空炭黑", "Obsidian"),
            SurfaceStyle::Midnight => i18n::tr("午夜深蓝", "Midnight Blue"),
            SurfaceStyle::Slate => i18n::tr("极简冷灰", "Minimal Slate"),
            SurfaceStyle::Porcelain => i18n::tr("象牙清雅 (亮色)", "Porcelain (Light)"),
        }
    }
}

/// 完整的运行时动态调色板
#[derive(Debug, Clone, Copy)]
pub struct ThemePalette {
    pub is_dark: bool,
    pub bg_primary: Color32,
    pub sidebar_bg: Color32,
    pub surface: Color32,
    pub surface_elevated: Color32,
    pub border: Color32,
    pub border_active: Color32,
    pub accent: Color32,
    pub accent_soft: Color32,
    pub accent_text: Color32,
    pub accent_blue: Color32,
    pub text_primary: Color32,
    pub text_secondary: Color32,
    pub text_muted: Color32,
    pub success: Color32,
    pub warning: Color32,
    pub danger: Color32,
}

impl Default for ThemePalette {
    fn default() -> Self {
        compute_palette(
            AccentTheme::Emerald,
            [16, 185, 129],
            SurfaceStyle::Obsidian,
        )
    }
}

fn lerp_u8(a: u8, b: u8, t: f32) -> u8 {
    ((a as f32) * (1.0 - t) + (b as f32) * t)
        .round()
        .clamp(0.0, 255.0) as u8
}

pub fn mix_color(base: Color32, overlay: Color32, t: f32) -> Color32 {
    Color32::from_rgb(
        lerp_u8(base.r(), overlay.r(), t),
        lerp_u8(base.g(), overlay.g(), t),
        lerp_u8(base.b(), overlay.b(), t),
    )
}

/// 根据强调色与底色基调实时计算调色板
pub fn compute_palette(
    accent_theme: AccentTheme,
    custom_rgb: [u8; 3],
    surface: SurfaceStyle,
) -> ThemePalette {
    let [ar, ag, ab] = accent_theme.preview_rgb(custom_rgb);
    let accent = Color32::from_rgb(ar, ag, ab);

    // 相对亮度判断主按钮前景文字用深色还是浅色
    let luminance = 0.2126 * (ar as f32 / 255.0)
        + 0.7152 * (ag as f32 / 255.0)
        + 0.0722 * (ab as f32 / 255.0);
    let accent_text = if luminance > 0.52 {
        Color32::from_rgb(10, 18, 28)
    } else {
        Color32::from_rgb(248, 250, 252)
    };

    let (
        is_dark,
        bg_primary,
        sidebar_bg,
        surf,
        surf_elevated,
        border,
        text_primary,
        text_secondary,
        text_muted,
        success,
        warning,
        danger,
        accent_blue,
    ) = match surface {
        SurfaceStyle::Obsidian => (
            true,
            Color32::from_rgb(11, 15, 23),
            Color32::from_rgb(15, 21, 32),
            Color32::from_rgb(21, 29, 44),
            Color32::from_rgb(28, 38, 56),
            Color32::from_rgb(38, 51, 74),
            Color32::from_rgb(241, 245, 249),
            Color32::from_rgb(148, 163, 184),
            Color32::from_rgb(100, 116, 139),
            Color32::from_rgb(52, 211, 153),
            Color32::from_rgb(251, 191, 36),
            Color32::from_rgb(248, 113, 113),
            Color32::from_rgb(56, 189, 248),
        ),
        SurfaceStyle::Midnight => (
            true,
            Color32::from_rgb(10, 17, 34),
            Color32::from_rgb(13, 24, 46),
            Color32::from_rgb(19, 34, 62),
            Color32::from_rgb(26, 45, 80),
            Color32::from_rgb(41, 66, 110),
            Color32::from_rgb(240, 246, 255),
            Color32::from_rgb(156, 175, 206),
            Color32::from_rgb(104, 127, 166),
            Color32::from_rgb(52, 211, 153),
            Color32::from_rgb(251, 191, 36),
            Color32::from_rgb(248, 113, 113),
            Color32::from_rgb(96, 165, 250),
        ),
        SurfaceStyle::Slate => (
            true,
            Color32::from_rgb(20, 22, 27),
            Color32::from_rgb(25, 28, 34),
            Color32::from_rgb(33, 37, 45),
            Color32::from_rgb(42, 47, 57),
            Color32::from_rgb(60, 67, 82),
            Color32::from_rgb(244, 244, 245),
            Color32::from_rgb(161, 161, 170),
            Color32::from_rgb(113, 113, 122),
            Color32::from_rgb(74, 222, 128),
            Color32::from_rgb(250, 204, 21),
            Color32::from_rgb(248, 113, 113),
            Color32::from_rgb(56, 189, 248),
        ),
        SurfaceStyle::Porcelain => (
            false,
            Color32::from_rgb(244, 246, 250),
            Color32::from_rgb(235, 239, 246),
            Color32::from_rgb(255, 255, 255),
            Color32::from_rgb(241, 245, 249),
            Color32::from_rgb(214, 221, 232),
            Color32::from_rgb(15, 23, 42),
            Color32::from_rgb(71, 85, 105),
            Color32::from_rgb(120, 134, 154),
            Color32::from_rgb(22, 163, 74),
            Color32::from_rgb(217, 119, 6),
            Color32::from_rgb(220, 38, 38),
            Color32::from_rgb(2, 132, 199),
        ),
    };

    let accent_soft = if is_dark {
        mix_color(surf, accent, 0.22)
    } else {
        mix_color(surf, accent, 0.14)
    };

    ThemePalette {
        is_dark,
        bg_primary,
        sidebar_bg,
        surface: surf,
        surface_elevated: surf_elevated,
        border,
        border_active: accent,
        accent,
        accent_soft,
        accent_text,
        accent_blue,
        text_primary,
        text_secondary,
        text_muted,
        success,
        warning,
        danger,
    }
}

static CURRENT_PALETTE: OnceLock<RwLock<ThemePalette>> = OnceLock::new();

fn palette_lock() -> &'static RwLock<ThemePalette> {
    CURRENT_PALETTE.get_or_init(|| RwLock::new(ThemePalette::default()))
}

pub fn set_current(p: ThemePalette) {
    if let Ok(mut guard) = palette_lock().write() {
        *guard = p;
    }
}

pub fn current() -> ThemePalette {
    palette_lock()
        .read()
        .map(|g| *g)
        .unwrap_or_default()
}

/// 将动态调色板应用到 egui 上下文
pub fn apply_theme(ctx: &Context, p: &ThemePalette) {
    let mut style = (*ctx.style()).clone();
    let mut visuals = if p.is_dark {
        Visuals::dark()
    } else {
        Visuals::light()
    };

    visuals.panel_fill = p.bg_primary;
    visuals.window_fill = p.surface;
    visuals.extreme_bg_color = if p.is_dark {
        mix_color(p.bg_primary, Color32::BLACK, 0.25)
    } else {
        Color32::WHITE
    };
    visuals.faint_bg_color = p.surface_elevated;

    visuals.override_text_color = Some(p.text_primary);
    visuals.hyperlink_color = p.accent_blue;

    let hovered_bg = mix_color(p.surface_elevated, p.accent, 0.12);
    let active_bg = mix_color(p.surface_elevated, p.accent, 0.20);

    visuals.widgets.noninteractive.rounding = Rounding::same(8.0);
    visuals.widgets.noninteractive.bg_fill = p.surface;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, p.border);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, p.text_primary);

    visuals.widgets.inactive.rounding = Rounding::same(8.0);
    visuals.widgets.inactive.bg_fill = p.surface_elevated;
    visuals.widgets.inactive.weak_bg_fill = p.surface_elevated;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, p.border);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, p.text_primary);

    visuals.widgets.hovered.rounding = Rounding::same(8.0);
    visuals.widgets.hovered.bg_fill = hovered_bg;
    visuals.widgets.hovered.weak_bg_fill = hovered_bg;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, mix_color(p.border, p.accent, 0.5));
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, p.text_primary);

    visuals.widgets.active.rounding = Rounding::same(8.0);
    visuals.widgets.active.bg_fill = active_bg;
    visuals.widgets.active.bg_stroke = Stroke::new(1.0_f32, p.accent);
    visuals.widgets.active.fg_stroke = Stroke::new(1.0_f32, p.text_primary);

    visuals.selection.bg_fill = p.accent_soft;
    visuals.selection.stroke = Stroke::new(1.0_f32, p.accent);

    visuals.window_rounding = Rounding::same(12.0);
    visuals.window_stroke = Stroke::new(1.0_f32, p.border);

    style.visuals = visuals;
    style.text_styles.insert(
        TextStyle::Heading,
        FontId::new(FONT_TITLE, FontFamily::Proportional),
    );
    style.text_styles.insert(
        TextStyle::Body,
        FontId::new(FONT_BODY, FontFamily::Proportional),
    );
    style.text_styles.insert(
        TextStyle::Button,
        FontId::new(FONT_BODY, FontFamily::Proportional),
    );
    style.text_styles.insert(
        TextStyle::Small,
        FontId::new(FONT_CAPTION, FontFamily::Proportional),
    );
    style.text_styles.insert(
        TextStyle::Monospace,
        FontId::new(FONT_CAPTION, FontFamily::Monospace),
    );

    style.spacing.item_spacing = egui::vec2(8.0, 8.0);
    style.spacing.button_padding = egui::vec2(12.0, 4.0);
    style.spacing.interact_size.y = 30.0;
    style.spacing.window_margin = egui::Margin::same(14.0);

    ctx.set_style(style);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_compute_palette_variants() {
        let dark_p = compute_palette(
            AccentTheme::Twilight,
            [0, 0, 0],
            SurfaceStyle::Midnight,
        );
        assert!(dark_p.is_dark);
        assert_eq!(dark_p.accent, Color32::from_rgb(139, 92, 246));

        let light_p = compute_palette(
            AccentTheme::Custom,
            [250, 220, 100],
            SurfaceStyle::Porcelain,
        );
        assert!(!light_p.is_dark);
        // 高亮度强调色上按钮文字应自动转为深色保证对比度
        assert_eq!(light_p.accent_text, Color32::from_rgb(10, 18, 28));
    }
}
