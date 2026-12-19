use egui::{Color32, Pos2, RichText, Rounding, Stroke};

use crate::app::{LauncherApp, Page};
use crate::model::mods::ContentKind;
use crate::model::task::LogLevel;
use crate::ui::{
    animated_card_frame, card_frame, i18n, loader_badge, pill_badge, primary_button,
    row_right_first, row_right_first_with, secondary_button, theme, truncated_label,
};

/// Vespera 现代 Bento Grid 启动概览主页（含流动极光光晕与星尘微粒动画）
pub fn render_home(app: &mut LauncherApp, ui: &mut egui::Ui) {
    let p = theme::current();
    let time = ui.ctx().input(|i| i.time);
    let anim = app.config.enable_animations;

    egui::ScrollArea::vertical().show(ui, |ui| {
        // 1. 顶部 Hero 横幅（Painter 绘制呼吸极光光晕 + 星尘微粒）
        let hero_height = 148.0;
        let (hero_rect, _) = ui.allocate_exact_size(
            egui::vec2(ui.available_width(), hero_height),
            egui::Sense::hover(),
        );
        {
            let painter = ui.painter_at(hero_rect);
            painter.rect_filled(hero_rect, Rounding::same(14.0), p.surface);

            let drift_x = if anim { (time * 0.7).sin() as f32 * 24.0 } else { 0.0 };
            let drift_y = if anim { (time * 0.5).cos() as f32 * 10.0 } else { 0.0 };

            painter.circle_filled(
                Pos2::new(
                    hero_rect.right() - 105.0 + drift_x,
                    hero_rect.top() + 38.0 + drift_y,
                ),
                104.0,
                Color32::from_rgba_unmultiplied(p.accent.r(), p.accent.g(), p.accent.b(), 24),
            );
            painter.circle_filled(
                Pos2::new(
                    hero_rect.right() - 230.0 - drift_x * 0.7,
                    hero_rect.bottom() - 18.0 - drift_y,
                ),
                82.0,
                Color32::from_rgba_unmultiplied(
                    p.accent_blue.r(),
                    p.accent_blue.g(),
                    p.accent_blue.b(),
                    18,
                ),
            );

            if anim {
                for idx in 0..8 {
                    let f = idx as f32;
                    let sx = hero_rect.right()
                        - 40.0
                        - f * 38.0
                        + ((time * 0.9 + f as f64).sin() as f32) * 8.0;
                    let sy = hero_rect.top()
                        + 26.0
                        + ((idx * 37) % 86) as f32
                        + ((time * 1.1 + f as f64 * 1.3).cos() as f32) * 6.0;
                    let alpha =
                        (60.0 + 70.0 * (((time * 1.6 + f as f64).sin() as f32) * 0.5 + 0.5)) as u8;
                    painter.circle_filled(
                        Pos2::new(sx, sy),
                        1.8 + (idx % 2) as f32 * 0.8,
                        Color32::from_rgba_unmultiplied(
                            p.accent.r(),
                            p.accent.g(),
                            p.accent.b(),
                            alpha,
                        ),
                    );
                }
            }

            painter.rect_stroke(
                hero_rect,
                Rounding::same(14.0),
                Stroke::new(1.0_f32, p.border),
            );
        }

        let inner_rect = hero_rect.shrink2(egui::vec2(22.0, 16.0));
        ui.allocate_new_ui(egui::UiBuilder::new().max_rect(inner_rect), |ui| {
            row_right_first_with(
                ui,
                app,
                |ui, app| {
                    let can_launch = !app.game_running
                        && !app.launching_preparing
                        && !app.has_running_tasks()
                        && app.config.active_account().is_some()
                        && app.config.selected_version.is_some();
                    let label = if app.game_running {
                        i18n::tr("游戏运行中...", "Running...")
                    } else if app.launching_preparing {
                        i18n::tr("校验凭据中...", "Preparing...")
                    } else if app.has_running_tasks() {
                        i18n::tr("后台下载中...", "Downloading...")
                    } else {
                        i18n::tr("▶ 启动 Minecraft", "▶ Play Minecraft")
                    };
                    if primary_button(ui, can_launch, label, egui::vec2(170.0, 46.0)).clicked() {
                        app.trigger_launch_game();
                    }
                },
                |ui, app| {
                    ui.vertical(|ui| {
                        ui.horizontal_wrapped(|ui| {
                            ui.label(
                                RichText::new(i18n::tr("Vespera · 星暮起航", "Vespera · Twilight Launch"))
                                    .size(theme::FONT_TITLE)
                                    .strong()
                                    .color(p.text_primary),
                            );
                            if let Some(vid) = &app.config.selected_version {
                                if let Some(info) =
                                    app.installed_versions.iter().find(|v| &v.id == vid)
                                {
                                    loader_badge(ui, info.loader_kind);
                                }
                            }
                            pill_badge(
                                ui,
                                app.config.perf_preset.display_name(),
                                p.accent_blue,
                                theme::mix_color(p.surface, p.accent_blue, 0.16),
                            );
                        });

                        ui.add_space(3.0);
                        ui.add(
                            egui::Label::new(
                                RichText::new(i18n::tagline_by_index(app.tagline_index))
                                    .size(theme::FONT_CAPTION)
                                    .italics()
                                    .color(p.accent),
                            )
                            .wrap(),
                        );
                        ui.add_space(3.0);
                        let active_ver = app
                            .config
                            .selected_version
                            .as_deref()
                            .unwrap_or_else(|| {
                                i18n::tr(
                                    "尚未选择版本，前往“下载 Minecraft”安装",
                                    "No instance selected. Visit Download Minecraft.",
                                )
                            });
                        let player = app
                            .config
                            .active_account()
                            .map(|a| a.username.as_str())
                            .unwrap_or_else(|| i18n::tr("未登录账号", "No account"));
                        truncated_label(
                            ui,
                            &format!(
                                "{}：{active_ver}   ·   {}：{player}",
                                i18n::tr("实例", "Instance"),
                                i18n::tr("玩家", "Player")
                            ),
                            theme::FONT_BODY,
                            p.text_secondary,
                            false,
                        );
                        ui.add_space(8.0);
                        ui.horizontal_wrapped(|ui| {
                            let ctx = ui.ctx().clone();
                            if secondary_button(ui, true, i18n::tr("管理实例与投影", "Instances"))
                                .clicked()
                            {
                                app.switch_page(&ctx, Page::Versions);
                            }
                            if secondary_button(ui, true, i18n::tr("内容下载中心", "Downloads"))
                                .clicked()
                            {
                                app.switch_page(&ctx, Page::DownloadMods);
                            }
                            if secondary_button(ui, true, i18n::tr("帧率优化", "Performance"))
                                .clicked()
                            {
                                app.switch_page(&ctx, Page::Performance);
                            }
                            if secondary_button(ui, true, i18n::tr("打开游戏目录", "Game Folder"))
                                .clicked()
                            {
                                let dir = app.config.game_dir.clone();
                                app.open_directory(&dir);
                            }
                        });
                    });
                },
            );
        });

        ui.add_space(14.0);

        // 2. 三列 Bento 概览卡片
        ui.columns(3, |cols| {
            animated_card_frame(&mut cols[0], "home_bento_ver", anim, |ui| {
                ui.set_width(ui.available_width());
                ui.set_min_height(138.0);
                ui.label(
                    RichText::new(i18n::tr("游戏版本库", "Instances"))
                        .size(theme::FONT_SECTION)
                        .strong()
                        .color(p.text_primary),
                );
                ui.label(
                    RichText::new(format!(
                        "{} {} · {} {}",
                        i18n::tr("本地实例", "Instances"),
                        app.installed_versions.len(),
                        i18n::tr("世界", "Worlds"),
                        app.worlds.len()
                    ))
                    .size(theme::FONT_CAPTION)
                    .color(p.text_secondary),
                );
                ui.add_space(8.0);

                if app.installed_versions.is_empty() {
                    if secondary_button(ui, true, i18n::tr("下载 Minecraft", "Download MC"))
                        .clicked()
                    {
                        let ctx = ui.ctx().clone();
                        app.switch_page(&ctx, Page::DownloadMc);
                    }
                } else {
                    let current_label = app
                        .config
                        .selected_version
                        .clone()
                        .unwrap_or_else(|| i18n::tr("请选择版本", "Select version").to_string());
                    let mut changed = None;
                    egui::ComboBox::from_id_salt("home_version_select")
                        .width(ui.available_width())
                        .selected_text(current_label)
                        .show_ui(ui, |ui| {
                            for ver in &app.installed_versions {
                                let selected =
                                    app.config.selected_version.as_deref() == Some(ver.id.as_str());
                                let label =
                                    format!("{} [{}]", ver.id, ver.loader_kind.display_name());
                                if ui.selectable_label(selected, label).clicked() {
                                    changed = Some(ver.id.clone());
                                }
                            }
                        });
                    if let Some(v) = changed {
                        app.config.selected_version = Some(v.clone());
                        app.mod_target_version = Some(v.clone());
                        app.sync_mod_filters_from_version(&v);
                        app.save_config();
                        app.trigger_refresh_local_mods();
                        app.trigger_refresh_local_shaders();
                        app.trigger_refresh_local_resourcepacks();
                        app.trigger_refresh_local_schematics();
                        app.trigger_refresh_worlds();
                    }
                }

                ui.add_space(8.0);
                ui.horizontal_wrapped(|ui| {
                    if ui.small_button(i18n::tr("刷新实例", "Refresh")).clicked() {
                        app.trigger_scan_versions();
                    }
                    if let Some(vid) = app.config.selected_version.clone() {
                        if ui.small_button(i18n::tr("下载 Mod", "Get Mods")).clicked() {
                            let ctx = ui.ctx().clone();
                            app.jump_to_content_for_version(&ctx, &vid, ContentKind::Mod);
                        }
                    }
                });
            });

            animated_card_frame(&mut cols[1], "home_bento_perf", anim, |ui| {
                ui.set_width(ui.available_width());
                ui.set_min_height(138.0);
                ui.label(
                    RichText::new(i18n::tr("性能与帧率调优", "Performance"))
                        .size(theme::FONT_SECTION)
                        .strong()
                        .color(p.text_primary),
                );
                ui.label(
                    RichText::new(format!(
                        "{}: {} MB",
                        i18n::tr("本机物理内存", "System RAM"),
                        app.system_memory_mb
                    ))
                    .size(theme::FONT_CAPTION)
                    .color(p.text_secondary),
                );
                ui.add_space(6.0);
                ui.label(
                    RichText::new(format!(
                        "{}: {} - {} MB",
                        i18n::tr("分配堆内存", "Heap RAM"),
                        app.config.min_memory_mb,
                        app.config.max_memory_mb
                    ))
                    .size(theme::FONT_BODY)
                    .color(p.text_primary),
                );
                truncated_label(
                    ui,
                    &format!(
                        "{}: {}",
                        i18n::tr("GC 预设", "GC Preset"),
                        app.config.perf_preset.display_name()
                    ),
                    theme::FONT_CAPTION,
                    p.accent,
                    false,
                );
                ui.add_space(8.0);
                if ui
                    .small_button(i18n::tr("打开性能优化中心", "Open Performance"))
                    .clicked()
                {
                    let ctx = ui.ctx().clone();
                    app.switch_page(&ctx, Page::Performance);
                }
            });

            animated_card_frame(&mut cols[2], "home_bento_env", anim, |ui| {
                ui.set_width(ui.available_width());
                ui.set_min_height(138.0);
                ui.label(
                    RichText::new(i18n::tr("运行环境与外观", "Environment & Theme"))
                        .size(theme::FONT_SECTION)
                        .strong()
                        .color(p.text_primary),
                );
                ui.label(
                    RichText::new(format!(
                        "{}: {}",
                        i18n::tr("可用 Java 运行时", "Detected Java"),
                        app.javas.len()
                    ))
                    .size(theme::FONT_CAPTION)
                    .color(p.text_secondary),
                );
                ui.add_space(6.0);
                truncated_label(
                    ui,
                    &format!(
                        "{}: {} · {}",
                        i18n::tr("配色方案", "Theme"),
                        app.config.accent_theme.display_name(),
                        app.config.surface_style.display_name()
                    ),
                    theme::FONT_BODY,
                    p.text_primary,
                    false,
                );
                truncated_label(
                    ui,
                    &format!(
                        "{}: {} · {}: {}",
                        i18n::tr("版本隔离", "Isolation"),
                        if app.config.isolate_versions {
                            i18n::tr("开启", "On")
                        } else {
                            i18n::tr("关闭", "Off")
                        },
                        i18n::tr("防休眠", "Anti-Sleep"),
                        if app.config.prevent_sleep_throttle {
                            i18n::tr("开启", "On")
                        } else {
                            i18n::tr("关闭", "Off")
                        }
                    ),
                    theme::FONT_CAPTION,
                    p.success,
                    false,
                );
                ui.add_space(8.0);
                if ui
                    .small_button(i18n::tr("自定义颜色与设置", "Settings & Theme"))
                    .clicked()
                {
                    let ctx = ui.ctx().clone();
                    app.switch_page(&ctx, Page::Settings);
                }
            });
        });

        ui.add_space(14.0);

        // 3. 底部：最近日志预览卡片
        card_frame(ui, |ui| {
            ui.set_width(ui.available_width());
            row_right_first(
                ui,
                |ui| {
                    if ui.small_button(i18n::tr("查看完整日志", "All Logs")).clicked() {
                        let ctx = ui.ctx().clone();
                        app.switch_page(&ctx, Page::Logs);
                    }
                },
                |ui| {
                    ui.label(
                        RichText::new(i18n::tr("最近运行日志", "Recent Logs"))
                            .size(theme::FONT_SECTION)
                            .strong()
                            .color(p.text_primary),
                    );
                },
            );
            ui.add_space(6.0);

            if app.logs.is_empty() {
                ui.label(
                    RichText::new(i18n::tr(
                        "暂无运行日志，启动游戏或安装加载器后会实时记录。",
                        "No logs yet. Launch Minecraft or install a loader to stream output here.",
                    ))
                    .size(theme::FONT_BODY)
                    .color(p.text_muted),
                );
            } else {
                let start = app.logs.len().saturating_sub(6);
                for line in app.logs.iter().skip(start) {
                    let color = match line.level {
                        LogLevel::Error => p.danger,
                        LogLevel::Warn => p.warning,
                        LogLevel::Info => p.text_secondary,
                    };
                    ui.add(
                        egui::Label::new(
                            RichText::new(format!("[{}] {}", line.timestamp, line.text))
                                .monospace()
                                .size(theme::FONT_CAPTION)
                                .color(color),
                        )
                        .truncate(),
                    );
                }
            }
        });
    });
}
