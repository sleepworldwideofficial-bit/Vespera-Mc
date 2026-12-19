use egui::{Pos2, RichText, Rounding, Stroke, Ui};

use crate::app::{LauncherApp, Page};
use crate::ui::{draw_brand_icon, i18n, pill_badge, primary_button, theme, truncated_label};

/// 渲染 Vespera 左侧分组导航栏与悬浮底部启动控制卡
pub fn render_sidebar(app: &mut LauncherApp, ui: &mut Ui) {
    let p = theme::current();
    let time = ui.ctx().input(|i| i.time);
    let anim = app.config.enable_animations;

    ui.vertical(|ui| {
        ui.add_space(4.0);
        // 品牌标志区：Vespera · 暮星
        ui.horizontal(|ui| {
            draw_brand_icon(ui, 30.0, time, anim);
            ui.vertical(|ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("Vespera")
                            .size(theme::FONT_TITLE)
                            .strong()
                            .color(p.text_primary),
                    );
                    pill_badge(ui, i18n::tr("暮星", "Twilight"), p.accent, p.accent_soft);
                });
                ui.label(
                    RichText::new(i18n::tr(
                        "v1.0.0 · 跨平台原生启动器",
                        "v1.0.0 · Native Launcher",
                    ))
                    .size(theme::FONT_BADGE)
                    .color(p.text_muted),
                );
            });
        });

        ui.add_space(8.0);

        let groups: [(&str, &[(Page, &str)]); 3] = [
            (
                i18n::tr("概览", "OVERVIEW"),
                &[
                    (Page::Home, i18n::tr("启动概览", "Home")),
                    (Page::Versions, i18n::tr("实例 · 世界 · 投影", "Instances")),
                    (Page::Accounts, i18n::tr("账号管理", "Accounts")),
                ],
            ),
            (
                i18n::tr("内容发现", "DISCOVER"),
                &[
                    (Page::DownloadMc, i18n::tr("下载 Minecraft", "Minecraft")),
                    (Page::DownloadMods, i18n::tr("内容下载中心", "Downloads")),
                    (Page::AiModpack, i18n::tr("AI 制作整合包", "AI Modpack")),
                ],
            ),
            (
                i18n::tr("优化与系统", "SYSTEM"),
                &[
                    (Page::Performance, i18n::tr("性能优化", "Performance")),
                    (Page::Logs, i18n::tr("实时日志", "Logs")),
                    (Page::Settings, i18n::tr("外观与设置", "Settings")),
                ],
            ),
        ];

        let mut next_page = None;
        for (group_title, items) in groups {
            ui.add_space(4.0);
            ui.label(
                RichText::new(group_title)
                    .size(theme::FONT_BADGE)
                    .strong()
                    .color(p.text_muted),
            );
            ui.add_space(2.0);

            for &(target, label) in items {
                let selected = app.page == target;
                let row_size = egui::vec2(ui.available_width(), 31.0);
                let (rect, resp) = ui.allocate_exact_size(row_size, egui::Sense::click());
                let hovered = resp.hovered();

                let hover_t = if anim {
                    ui.ctx()
                        .animate_bool_with_time(ui.make_persistent_id(("nav", label)), hovered, 0.14)
                } else if hovered {
                    1.0
                } else {
                    0.0
                };

                if selected {
                    ui.painter()
                        .rect_filled(rect, Rounding::same(8.0), p.accent_soft);
                    let bar = egui::Rect::from_min_size(
                        Pos2::new(rect.left() + 2.0, rect.top() + 7.0),
                        egui::vec2(3.0, rect.height() - 14.0),
                    );
                    ui.painter().rect_filled(bar, Rounding::same(2.0), p.accent);
                } else if hover_t > 0.01 {
                    let bg = theme::mix_color(p.sidebar_bg, p.surface_elevated, hover_t);
                    ui.painter().rect_filled(rect, Rounding::same(8.0), bg);
                }

                let text_color = if selected {
                    p.accent
                } else {
                    theme::mix_color(p.text_secondary, p.text_primary, hover_t)
                };
                ui.painter().text(
                    Pos2::new(rect.left() + 14.0, rect.center().y),
                    egui::Align2::LEFT_CENTER,
                    label,
                    egui::FontId::proportional(theme::FONT_BODY),
                    text_color,
                );

                if resp.clicked() {
                    next_page = Some(target);
                }
            }
        }
        if let Some(target) = next_page {
            let ctx = ui.ctx().clone();
            app.switch_page(&ctx, target);
        }

        // 底部悬浮账号 + 快速启动卡片
        ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
            ui.add_space(2.0);
            egui::Frame::none()
                .fill(p.surface)
                .stroke(Stroke::new(1.0_f32, p.border))
                .rounding(Rounding::same(12.0))
                .inner_margin(egui::Margin::same(12.0))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());

                    if let Some(acc) = app.config.active_account().cloned() {
                        let head_tex = app.get_skin_head_texture(&acc);
                        ui.horizontal(|ui| {
                            let (avatar_rect, _) = ui.allocate_exact_size(
                                egui::vec2(30.0, 30.0),
                                egui::Sense::hover(),
                            );
                            if let Some(tid) = head_tex {
                                ui.put(
                                    avatar_rect,
                                    egui::Image::new((tid, avatar_rect.size()))
                                        .rounding(Rounding::same(6.0)),
                                );
                                ui.painter().rect_stroke(
                                    avatar_rect,
                                    Rounding::same(6.0),
                                    Stroke::new(1.0_f32, p.accent),
                                );
                            } else {
                                let initial = acc
                                    .username
                                    .chars()
                                    .next()
                                    .unwrap_or('S')
                                    .to_uppercase()
                                    .to_string();
                                ui.painter().circle_filled(
                                    avatar_rect.center(),
                                    15.0,
                                    p.accent_soft,
                                );
                                ui.painter().circle_stroke(
                                    avatar_rect.center(),
                                    15.0,
                                    Stroke::new(1.0_f32, p.accent),
                                );
                                ui.painter().text(
                                    avatar_rect.center(),
                                    egui::Align2::CENTER_CENTER,
                                    initial,
                                    egui::FontId::proportional(theme::FONT_SECTION),
                                    p.accent,
                                );
                            }

                            ui.vertical(|ui| {
                                truncated_label(
                                    ui,
                                    &acc.username,
                                    theme::FONT_BODY,
                                    p.text_primary,
                                    true,
                                );
                                ui.label(
                                    RichText::new(acc.account_type.display_name())
                                        .size(theme::FONT_BADGE)
                                        .color(p.text_muted),
                                );
                            });
                        });
                    } else {
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(i18n::tr("未登录账号", "No account"))
                                    .size(theme::FONT_CAPTION)
                                    .color(p.warning),
                            );
                            if ui.small_button(i18n::tr("登录", "Sign In")).clicked() {
                                let ctx = ui.ctx().clone();
                                app.switch_page(&ctx, Page::Accounts);
                            }
                        });
                    }

                    ui.add_space(6.0);
                    let ver_label = app
                        .config
                        .selected_version
                        .as_deref()
                        .unwrap_or_else(|| i18n::tr("未选择版本", "No version"));
                    truncated_label(
                        ui,
                        &format!("{}: {ver_label}", i18n::tr("版本", "Ver")),
                        theme::FONT_CAPTION,
                        if app.config.selected_version.is_some() {
                            p.text_secondary
                        } else {
                            p.warning
                        },
                        false,
                    );
                    ui.add_space(6.0);

                    let has_tasks = app.has_running_tasks();
                    let can_launch = !app.game_running
                        && !app.launching_preparing
                        && !has_tasks
                        && app.config.active_account().is_some()
                        && app.config.selected_version.is_some();

                    let btn_label = if app.game_running {
                        i18n::tr("游戏运行中...", "Running...")
                    } else if app.launching_preparing {
                        i18n::tr("校验凭据中...", "Preparing...")
                    } else if has_tasks {
                        i18n::tr("后台任务中...", "Downloading...")
                    } else {
                        i18n::tr("▶ 启动游戏", "▶ Play")
                    };

                    if primary_button(
                        ui,
                        can_launch,
                        btn_label,
                        egui::vec2(ui.available_width(), 38.0),
                    )
                    .clicked()
                    {
                        app.trigger_launch_game();
                    }

                    ui.add_space(5.0);
                    let about_btn = egui::Button::new(
                        RichText::new(i18n::tr("关于与免责声明", "About & Disclaimer"))
                            .size(theme::FONT_BADGE)
                            .color(p.text_secondary),
                    )
                    .fill(p.surface_elevated)
                    .stroke(Stroke::new(1.0_f32, p.border))
                    .rounding(Rounding::same(6.0))
                    .min_size(egui::vec2(ui.available_width(), 24.0));
                    if ui.add(about_btn).clicked() {
                        app.show_disclaimer_modal = true;
                    }
                });
        });
    });
}
