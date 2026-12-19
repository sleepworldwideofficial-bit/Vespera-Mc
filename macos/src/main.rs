#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod config;
mod core;
mod model;
mod ui;

use eframe::egui;
use std::sync::Arc;

use app::LauncherApp;

fn main() -> eframe::Result<()> {
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(4)
        .max_blocking_threads(32)
        .enable_all()
        .build()
        .expect("初始化 Tokio 异步运行时失败");

    let native_options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Vespera · 暮星")
            .with_inner_size([1280.0, 840.0])
            .with_min_inner_size([980.0, 640.0])
            .with_icon(Arc::new(generate_vespera_icon())),
        ..Default::default()
    };

    eframe::run_native(
        "Vespera · 暮星",
        native_options,
        Box::new(move |cc| {
            setup_cjk_fonts(&cc.egui_ctx);
            let cfg = config::Config::load();
            ui::i18n::set_current(cfg.language);
            let palette = ui::theme::compute_palette(
                cfg.accent_theme,
                cfg.custom_accent_rgb,
                cfg.surface_style,
            );
            ui::theme::set_current(palette);
            ui::theme::apply_theme(&cc.egui_ctx, &palette);
            Ok(Box::new(LauncherApp::new(rt, cc.egui_ctx.clone())))
        }),
    )
}

/// 纯数学光栅化生成 128x128 RGBA Vespera（暮星）应用图标：圆角深空渐变 + 柔光星环 + 等距棱镜立方体 + 四角星芒
fn generate_vespera_icon() -> egui::IconData {
    let size = 128usize;
    let mut rgba = vec![0u8; size * size * 4];
    let half = size as f32 * 0.5;
    let corner_r = 28.0_f32;
    let box_half = 56.0_f32;

    for y in 0..size {
        for x in 0..size {
            let px = x as f32 + 0.5 - half;
            let py = y as f32 + 0.5 - half;

            // 圆角矩形 SDF
            let qx = px.abs() - (box_half - corner_r);
            let qy = py.abs() - (box_half - corner_r);
            let dist = qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - corner_r;
            let bg_alpha = (0.5 - dist).clamp(0.0, 1.0);
            if bg_alpha <= 0.0 {
                continue;
            }

            // 背景：深空靛蓝到暮色炭黑渐变
            let t_grad = ((px + py) / (size as f32) + 0.5).clamp(0.0, 1.0);
            let mut r = 14.0 + 16.0 * (1.0 - t_grad);
            let mut g = 18.0 + 22.0 * (1.0 - t_grad);
            let mut b = 36.0 + 34.0 * (1.0 - t_grad);

            // 柔光暮紫与翡翠斜向极光晕
            let d_glow1 = ((px + 18.0).powi(2) + (py + 20.0).powi(2)).sqrt();
            let glow1 = (-d_glow1 * 0.032).exp();
            r += 16.0 * glow1;
            g += 120.0 * glow1;
            b += 95.0 * glow1;

            let d_glow2 = ((px - 22.0).powi(2) + (py - 18.0).powi(2)).sqrt();
            let glow2 = (-d_glow2 * 0.035).exp();
            r += 90.0 * glow2;
            g += 45.0 * glow2;
            b += 140.0 * glow2;

            // 外围星环
            let radius = (px * px + py * py).sqrt();
            let ring_dist = (radius - 42.0).abs();
            let ring = (1.0 - ring_dist / 1.8).clamp(0.0, 1.0) * 0.55;
            r = r * (1.0 - ring) + 110.0 * ring;
            g = g * (1.0 - ring) + 235.0 * ring;
            b = b * (1.0 - ring) + 200.0 * ring;

            // 等距棱镜六边形立方体（外半径 31）
            let hex_r = 31.0_f32;
            let ax = px.abs();
            let ay = py.abs();
            let in_hex = ax <= hex_r * 0.8660254 && (ax * 0.5 + ay * 0.8660254) <= hex_r * 0.8660254;
            if in_hex {
                // 判断三面（顶面 / 左面 / 右面）
                let diag_left = py + 0.57735 * px;
                let diag_right = py - 0.57735 * px;
                if diag_left < 0.0 && diag_right < 0.0 {
                    // 顶面：亮翡翠极光
                    r = 32.0;
                    g = 212.0;
                    b = 158.0;
                } else if px < 0.0 {
                    // 左面：深暮翡翠
                    r = 16.0;
                    g = 132.0;
                    b = 112.0;
                } else {
                    // 右面：深暮星紫蓝
                    r = 72.0;
                    g = 76.0;
                    b = 168.0;
                }
            }

            // 中心四角暮星（星芒形状）
            let star_metric = (px.abs().sqrt() + py.abs().sqrt()).powi(2);
            let star_glow = (-star_metric * 0.14).exp();
            let star_core = (1.0 - (star_metric / 9.5)).clamp(0.0, 1.0);
            let star = (star_glow * 0.55 + star_core * 0.95).clamp(0.0, 1.0);
            r = r * (1.0 - star) + 248.0 * star;
            g = g * (1.0 - star) + 252.0 * star;
            b = b * (1.0 - star) + 255.0 * star;

            let idx = (y * size + x) * 4;
            rgba[idx] = r.clamp(0.0, 255.0) as u8;
            rgba[idx + 1] = g.clamp(0.0, 255.0) as u8;
            rgba[idx + 2] = b.clamp(0.0, 255.0) as u8;
            rgba[idx + 3] = (bg_alpha * 255.0).round().clamp(0.0, 255.0) as u8;
        }
    }

    egui::IconData {
        rgba,
        width: size as u32,
        height: size as u32,
    }
}

/// 跨平台加载系统中英文字体作为主字体（Windows: 微软雅黑+Cascadia/Consolas；macOS: Hiragino+Menlo）
fn setup_cjk_fonts(ctx: &egui::Context) {
    #[cfg(target_os = "windows")]
    let (cjk_candidates, mono_candidates): (Vec<String>, Vec<String>) = {
        let windir = std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".to_string());
        let fonts_dir = format!("{windir}\\Fonts");
        (
            vec![
                format!("{fonts_dir}\\msyh.ttc"),
                format!("{fonts_dir}\\msyh.ttf"),
                format!("{fonts_dir}\\simhei.ttf"),
                format!("{fonts_dir}\\simsun.ttc"),
            ],
            vec![
                format!("{fonts_dir}\\CascadiaMono.ttf"),
                format!("{fonts_dir}\\consola.ttf"),
            ],
        )
    };
    #[cfg(target_os = "macos")]
    let (cjk_candidates, mono_candidates): (Vec<String>, Vec<String>) = (
        vec![
            "/System/Library/Fonts/Hiragino Sans GB.ttc".to_string(),
            "/System/Library/Fonts/PingFang.ttc".to_string(),
            "/System/Library/Fonts/STHeiti Medium.ttc".to_string(),
            "/System/Library/Fonts/STHeiti Light.ttc".to_string(),
            "/System/Library/Fonts/Supplemental/Arial Unicode.ttf".to_string(),
        ],
        vec![
            "/System/Library/Fonts/Menlo.ttc".to_string(),
            "/System/Library/Fonts/Monaco.ttf".to_string(),
        ],
    );
    #[cfg(all(not(target_os = "windows"), not(target_os = "macos")))]
    let (cjk_candidates, mono_candidates): (Vec<String>, Vec<String>) = (
        vec![
            "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc".to_string(),
            "/usr/share/fonts/truetype/wqy/wqy-zenhei.ttc".to_string(),
        ],
        vec![
            "/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf".to_string(),
        ],
    );

    let mut fonts = egui::FontDefinitions::default();
    let mut has_cjk = false;
    let mut has_mono = false;

    for path in cjk_candidates {
        if let Ok(bytes) = std::fs::read(&path) {
            let mut fd = egui::FontData::from_owned(bytes);
            if path.contains("Hiragino Sans GB") {
                // Hiragino Sans GB 自带较大 line_gap(0.5em)，按 0.25em 下移基线以抵消偏上问题
                fd.tweak.baseline_offset_factor = 0.25;
            }
            fonts.font_data.insert("cjk_primary".to_string(), fd);
            if let Some(fam) = fonts.families.get_mut(&egui::FontFamily::Proportional) {
                fam.insert(0, "cjk_primary".to_string());
            }
            has_cjk = true;
            break;
        }
    }

    for path in mono_candidates {
        if let Ok(bytes) = std::fs::read(&path) {
            fonts
                .font_data
                .insert("mono_primary".to_string(), egui::FontData::from_owned(bytes));
            if let Some(fam) = fonts.families.get_mut(&egui::FontFamily::Monospace) {
                fam.insert(0, "mono_primary".to_string());
            }
            has_mono = true;
            break;
        }
    }

    if has_cjk {
        if let Some(fam) = fonts.families.get_mut(&egui::FontFamily::Monospace) {
            let insert_idx = usize::from(!fam.is_empty());
            fam.insert(insert_idx, "cjk_primary".to_string());
        }
        // 移除被主字体覆盖的默认西文字体以减少内存占用（保留 emoji 字体供符号回退）
        fonts.font_data.remove("Ubuntu-Light");
        for fam in fonts.families.values_mut() {
            fam.retain(|name| name != "Ubuntu-Light");
        }
    }

    if has_mono {
        fonts.font_data.remove("Hack");
        for fam in fonts.families.values_mut() {
            fam.retain(|name| name != "Hack");
        }
    }

    ctx.set_fonts(fonts);
}
