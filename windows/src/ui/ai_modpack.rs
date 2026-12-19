use egui::RichText;

use crate::app::{InstanceTab, LauncherApp, Page};
use crate::core::ai_modpack::{BalanceStyle, PackScale};
use crate::model::loader::LoaderKind;
use crate::ui::{
    card_frame, i18n, loader_badge, page_header_with_actions, pill_badge, primary_button,
    row_right_first, secondary_button, sub_card_frame, theme,
    truncated_label, two_column_split_with,
};

const PROMPT_TEMPLATES: &[(&str, &str, &str, &str)] = &[
    (
        "轻度科技养老",
        "Cozy Tech & Farming",
        "我想玩一个轻松不肝的科技养老整合包，有机械动力、烹饪种田、背包整理、小地图、合成表查询和传送石，尽量流畅省内存。",
        "A relaxed cozy tech and farming modpack with Create, Farmer's Delight, inventory sorting, minimap, recipe viewer, waystones, and strong performance.",
    ),
    (
        "原版高帧率增强",
        "Vanilla+ High FPS",
        "保留原版生存核心体验，加上极致帧率优化、光影支持、更好的音效和自然景观细节增强、苹果皮、Jade、小地图和便捷整理。",
        "Keep vanilla survival feel with max FPS optimization, shader support, ambient sounds, AppleSkin, Jade, minimap, and quality-of-life tweaks.",
    ),
    (
        "魔法奇幻冒险",
        "Magic & Fantasy",
        "以魔法探索和遗迹冒险为主，加入法术系统、更好的地牢结构、丰富生物群系与宠物坐骑，难度适中，死亡不掉落。",
        "Magic exploration and dungeon adventure with spells, structures, rich biomes, mounts, balanced difficulty, and keepInventory friendly.",
    ),
    (
        "硬核地牢生存",
        "Hardcore RPG",
        "偏硬核的 RPG 生存与地牢挑战，有更强的战斗动作手感和装备词条、多样 Boss 与遗迹，并做好数值平衡与性能优化。",
        "Challenging RPG survival and dungeon crawling with improved combat, loot affixes, bosses, ruins, tuned balance, and good performance.",
    ),
];

/// DeepSeek AI 制作整合包工坊页面
pub fn render_ai_modpack(app: &mut LauncherApp, ui: &mut egui::Ui) {
    let p = theme::current();
    let has_ds_key = !app.effective_deepseek_api_key().is_empty();
    let mut go_settings = false;

    page_header_with_actions(
        ui,
        i18n::tr("DeepSeek AI 整合包工坊", "DeepSeek AI Modpack Studio"),
        i18n::tr(
            "输入玩法需求，由 DeepSeek 自动规划并下载 Minecraft、匹配安装去重 Mod，调优游戏配置与平衡性",
            "Describe your playstyle and let DeepSeek plan & install Minecraft, deduplicated mods, configs, and balance tweaks",
        ),
        |ui| {
            if has_ds_key {
                pill_badge(
                    ui,
                    i18n::tr("DeepSeek 已就绪", "DeepSeek Ready"),
                    p.success,
                    p.accent_soft,
                );
            } else {
                pill_badge(
                    ui,
                    i18n::tr("未配置 DeepSeek Key", "DeepSeek Key Missing"),
                    p.warning,
                    theme::mix_color(p.surface, p.warning, 0.2),
                );
                if secondary_button(
                    ui,
                    true,
                    i18n::tr("去设置填入 Key", "Set Key in Settings"),
                )
                .clicked()
                {
                    go_settings = true;
                }
            }
        },
    );

    if go_settings {
        let ctx = ui.ctx().clone();
        app.switch_page(&ctx, Page::Settings);
        return;
    }

    two_column_split_with(
        ui,
        app,
        0.42,
        12.0,
        |ui, app| render_left_request_panel(app, ui, has_ds_key),
        |ui, app| render_right_plan_or_report(app, ui),
    );
}

fn render_left_request_panel(app: &mut LauncherApp, ui: &mut egui::Ui, has_ds_key: bool) {
    let p = theme::current();
    let scroll_h = (ui.available_height() - 4.0).max(200.0);

    egui::ScrollArea::vertical()
        .id_salt("ai_modpack_left_scroll")
        .max_height(scroll_h)
        .show(ui, |ui| {
            // 1. 玩法需求与构建参数卡片
            card_frame(ui, |ui| {
                ui.set_width(ui.available_width());
                row_right_first(
                    ui,
                    |ui| {
                        pill_badge(
                            ui,
                            i18n::tr("自动去重保护", "Auto Dedup"),
                            p.accent,
                            p.accent_soft,
                        );
                    },
                    |ui| {
                        ui.label(
                            RichText::new(i18n::tr(
                                "1. 描述你的整合包需求",
                                "1. Describe Your Modpack",
                            ))
                            .size(theme::FONT_SECTION)
                            .strong()
                            .color(p.text_primary),
                        );
                    },
                );
                ui.add_space(6.0);

                ui.add(
                    egui::TextEdit::multiline(&mut app.ai_req.prompt)
                        .desired_rows(4)
                        .desired_width(ui.available_width())
                        .font(egui::FontId::proportional(theme::FONT_BODY))
                        .hint_text(i18n::tr(
                            "例如：想和朋友玩一个轻松的机械动力+农夫乐事养老整合包，带小地图和传送石，最好流畅不卡顿...",
                            "e.g. A smooth cozy Create + Farmer's Delight pack with minimap and waystones...",
                        )),
                );
                ui.add_space(6.0);

                ui.label(
                    RichText::new(i18n::tr("快捷灵感模板：", "Quick Templates:"))
                        .size(theme::FONT_CAPTION)
                        .color(p.text_muted),
                );
                ui.horizontal_wrapped(|ui| {
                    for (zh_lbl, en_lbl, zh_tpl, en_tpl) in PROMPT_TEMPLATES {
                        if ui.small_button(i18n::tr(zh_lbl, en_lbl)).clicked() {
                            app.ai_req.prompt = i18n::tr(zh_tpl, en_tpl).to_string();
                        }
                    }
                });

                ui.add_space(8.0);
                ui.separator();
                ui.add_space(6.0);

                // MC 版本约束
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        RichText::new(i18n::tr("MC 版本：", "MC Version:"))
                            .size(theme::FONT_CAPTION)
                            .color(p.text_secondary),
                    );
                    ui.add(
                        egui::TextEdit::singleline(&mut app.ai_req.mc_version_pref)
                            .desired_width(86.0)
                            .font(egui::FontId::proportional(theme::FONT_CAPTION))
                            .hint_text(i18n::tr("留空自动", "Auto")),
                    );
                    for v in ["", "1.20.1", "1.21.1", "1.21.4"] {
                        let lbl = if v.is_empty() {
                            i18n::tr("自动", "Auto")
                        } else {
                            v
                        };
                        let selected = app.ai_req.mc_version_pref.trim() == v;
                        if ui.selectable_label(selected, lbl).clicked() {
                            app.ai_req.mc_version_pref = v.to_string();
                        }
                    }
                });
                ui.add_space(4.0);

                // 加载器约束
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        RichText::new(i18n::tr("加载器：", "Loader:"))
                            .size(theme::FONT_CAPTION)
                            .color(p.text_secondary),
                    );
                    for (opt, lbl) in [
                        (None, i18n::tr("自动选择", "Auto")),
                        (Some(LoaderKind::Fabric), "Fabric"),
                        (Some(LoaderKind::Forge), "Forge"),
                        (Some(LoaderKind::NeoForge), "NeoForge"),
                    ] {
                        if ui
                            .selectable_label(app.ai_req.loader_pref == opt, lbl)
                            .clicked()
                        {
                            app.ai_req.loader_pref = opt;
                        }
                    }
                });
                ui.add_space(4.0);

                // 规模
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        RichText::new(i18n::tr("模组规模：", "Scale:"))
                            .size(theme::FONT_CAPTION)
                            .color(p.text_secondary),
                    );
                    for sc in [PackScale::Light, PackScale::Balanced, PackScale::Rich] {
                        if ui
                            .selectable_label(app.ai_req.scale == sc, sc.display_name())
                            .clicked()
                        {
                            app.ai_req.scale = sc;
                        }
                    }
                });
                ui.add_space(4.0);

                // 平衡倾向
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        RichText::new(i18n::tr("平衡倾向：", "Balance:"))
                            .size(theme::FONT_CAPTION)
                            .color(p.text_secondary),
                    );
                    for bs in [
                        BalanceStyle::Casual,
                        BalanceStyle::Standard,
                        BalanceStyle::Hardcore,
                    ] {
                        if ui
                            .selectable_label(app.ai_req.balance_style == bs, bs.display_name())
                            .clicked()
                        {
                            app.ai_req.balance_style = bs;
                        }
                    }
                });
                ui.add_space(6.0);

                ui.checkbox(
                    &mut app.ai_req.include_perf_mods,
                    RichText::new(i18n::tr(
                        "自动包含基础性能优化模组（Sodium/Embeddium、FerriteCore 等）",
                        "Include core optimization mods (Sodium/Embeddium, FerriteCore, etc.)",
                    ))
                    .size(theme::FONT_CAPTION),
                );
                ui.checkbox(
                    &mut app.ai_req.auto_apply_configs,
                    RichText::new(i18n::tr(
                        "构建时自动写入 options.txt 与平衡性预设（改前备份 .bak）",
                        "Auto-apply options.txt & balance presets (.bak backup)",
                    ))
                    .size(theme::FONT_CAPTION),
                );
                ui.add_space(10.0);

                let can_act = has_ds_key && !app.ai_plan_generating && !app.ai_building;
                ui.horizontal_wrapped(|ui| {
                    if secondary_button(
                        ui,
                        can_act,
                        if app.ai_plan_generating {
                            i18n::tr("DeepSeek 规划中...", "Planning...")
                        } else {
                            i18n::tr("生成方案预览", "Preview Plan")
                        },
                    )
                    .clicked()
                    {
                        app.trigger_generate_ai_modpack_plan(false);
                    }
                    if primary_button(
                        ui,
                        can_act,
                        if app.ai_building {
                            i18n::tr("正在自动构建...", "Building...")
                        } else {
                            i18n::tr("一键全自动制作", "Auto Build Now")
                        },
                        egui::vec2(142.0, 30.0),
                    )
                    .clicked()
                    {
                        app.trigger_generate_ai_modpack_plan(true);
                    }
                    if app.ai_plan_generating {
                        ui.spinner();
                    }
                });
            });

            ui.add_space(10.0);

            // 2. 现有实例 AI 深度平衡性调参卡片
            card_frame(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(
                    RichText::new(i18n::tr(
                        "2. 现有实例 AI 平衡性调参",
                        "2. Tune Existing Instance Configs",
                    ))
                    .size(theme::FONT_SECTION)
                    .strong()
                    .color(p.text_primary),
                );
                ui.add_space(3.0);
                ui.label(
                    RichText::new(i18n::tr(
                        "多数 Mod 首次进游戏后才会生成完整 config/。启动一次后可在此让 DeepSeek 读取真实配置并针对性调优。",
                        "Most mods generate config/ on first launch. Run once, then let DeepSeek tune real configs.",
                    ))
                    .size(theme::FONT_CAPTION)
                    .color(p.text_muted),
                );
                ui.add_space(6.0);

                let active_target = app
                    .ai_tune_target_version
                    .clone()
                    .or_else(|| app.config.selected_version.clone());

                egui::ComboBox::from_id_salt("ai_tune_target_combo")
                    .width((ui.available_width() - 8.0).max(160.0))
                    .selected_text(active_target.as_deref().unwrap_or_else(|| {
                        i18n::tr("请选择要调优的已安装实例", "Select an installed instance")
                    }))
                    .show_ui(ui, |ui| {
                        for v in &app.installed_versions {
                            let selected = active_target.as_deref() == Some(v.id.as_str());
                            if ui.selectable_label(selected, &v.id).clicked() {
                                app.ai_tune_target_version = Some(v.id.clone());
                            }
                        }
                    });

                ui.add_space(6.0);
                ui.add(
                    egui::TextEdit::multiline(&mut app.ai_tune_prompt)
                        .desired_rows(2)
                        .desired_width(ui.available_width())
                        .font(egui::FontId::proportional(theme::FONT_CAPTION))
                        .hint_text(i18n::tr(
                            "例如：提高流畅度、降低怪物压迫感、适度优化掉落物与渲染视距...",
                            "e.g. Boost FPS, soften mob difficulty, tune render distance...",
                        )),
                );
                ui.add_space(6.0);

                let can_tune = has_ds_key && active_target.is_some() && !app.ai_config_tuning;
                ui.horizontal(|ui| {
                    if secondary_button(
                        ui,
                        can_tune,
                        if app.ai_config_tuning {
                            i18n::tr("AI 调参中...", "Tuning...")
                        } else {
                            i18n::tr("DeepSeek 调优真实配置", "Tune Real Configs")
                        },
                    )
                    .clicked()
                    {
                        if let Some(vid) = active_target.clone() {
                            let goal = app.ai_tune_prompt.clone();
                            app.trigger_ai_tune_instance_configs(vid, goal);
                        }
                    }
                    if app.ai_config_tuning {
                        ui.spinner();
                    }
                });

                if let Some(summary) = &app.ai_last_tune_summary {
                    ui.add_space(6.0);
                    sub_card_frame(ui, false, |ui| {
                        ui.set_width(ui.available_width());
                        ui.label(
                            RichText::new(format!(
                                "{}: {} {} / {} {} (.bak)",
                                i18n::tr("最近调优", "Last Tune"),
                                i18n::tr("已应用", "applied"),
                                summary.applied,
                                i18n::tr("跳过", "skipped"),
                                summary.skipped
                            ))
                            .size(theme::FONT_CAPTION)
                            .strong()
                            .color(p.success),
                        );
                        for line in summary.details.iter().take(6) {
                            ui.label(
                                RichText::new(format!("• {line}"))
                                    .size(theme::FONT_BADGE)
                                    .color(p.text_secondary),
                            );
                        }
                    });
                }
            });
        });
}

fn render_right_plan_or_report(app: &mut LauncherApp, ui: &mut egui::Ui) {
    let p = theme::current();
    let scroll_h = (ui.available_height() - 4.0).max(200.0);

    egui::ScrollArea::vertical()
        .id_salt("ai_modpack_right_scroll")
        .max_height(scroll_h)
        .show(ui, |ui| {
            let mut has_any = false;

            // 构建完成报告
            if let Some(report) = app.ai_build_report.clone() {
                has_any = true;
                let mut action_launch = false;
                let mut action_open_tab: Option<InstanceTab> = None;
                let mut action_export = false;

                card_frame(ui, |ui| {
                    ui.set_width(ui.available_width());
                    row_right_first(
                        ui,
                        |ui| {
                            loader_badge(ui, report.loader);
                            pill_badge(
                                ui,
                                &format!("MC {}", report.mc_version),
                                p.accent,
                                p.accent_soft,
                            );
                            pill_badge(ui, i18n::tr("构建完成", "Built"), p.success, p.accent_soft);
                        },
                        |ui| {
                            truncated_label(
                                ui,
                                &format!("{}: {}", i18n::tr("实例", "Instance"), report.instance_id),
                                theme::FONT_SECTION,
                                p.text_primary,
                                true,
                            );
                        },
                    );
                    ui.add_space(6.0);

                    ui.horizontal_wrapped(|ui| {
                        pill_badge(
                            ui,
                            &format!(
                                "{} {}",
                                i18n::tr("已装 Mod", "Installed"),
                                report.installed_mods.len()
                            ),
                            p.success,
                            p.accent_soft,
                        );
                        pill_badge(
                            ui,
                            &format!("{} +{}", i18n::tr("前置依赖", "Deps"), report.extra_deps_count),
                            p.accent,
                            p.accent_soft,
                        );
                        pill_badge(
                            ui,
                            &format!(
                                "{} {}",
                                i18n::tr("跳过重复", "Duplicates"),
                                report.skipped_duplicates.len()
                            ),
                            p.warning,
                            theme::mix_color(p.surface, p.warning, 0.18),
                        );
                        pill_badge(
                            ui,
                            &format!(
                                "{} {}",
                                i18n::tr("未适配", "Missing"),
                                report.unavailable_mods.len()
                            ),
                            p.text_muted,
                            p.surface_elevated,
                        );
                        pill_badge(
                            ui,
                            &format!(
                                "{} {}",
                                i18n::tr("应用配置", "Configs"),
                                report.config_applied
                            ),
                            p.accent,
                            p.accent_soft,
                        );
                    });

                    ui.add_space(6.0);
                    if !report.balance_notes.is_empty() {
                        ui.label(
                            RichText::new(format!(
                                "{}: {}",
                                i18n::tr("平衡性建议", "Balance Notes"),
                                report.balance_notes
                            ))
                            .size(theme::FONT_CAPTION)
                            .color(p.text_secondary),
                        );
                        ui.add_space(4.0);
                    }

                    ui.horizontal_wrapped(|ui| {
                        if primary_button(
                            ui,
                            !app.game_running,
                            i18n::tr("立即启动实例", "Launch Instance"),
                            egui::vec2(124.0, 28.0),
                        )
                        .clicked()
                        {
                            action_launch = true;
                        }
                        if secondary_button(ui, true, i18n::tr("管理本地 Mod", "Local Mods"))
                            .clicked()
                        {
                            action_open_tab = Some(InstanceTab::Mods);
                        }
                        if secondary_button(ui, true, i18n::tr("可视化改配置", "Edit Configs"))
                            .clicked()
                        {
                            action_open_tab = Some(InstanceTab::Configs);
                        }
                        if secondary_button(ui, true, i18n::tr("导出 .mrpack", "Export .mrpack"))
                            .clicked()
                        {
                            action_export = true;
                        }
                    });

                    if !report.skipped_duplicates.is_empty() {
                        ui.add_space(6.0);
                        ui.collapsing(
                            RichText::new(format!(
                                "{} ({})",
                                i18n::tr("查看自动跳过的重复 Mod", "Skipped Duplicate Mods"),
                                report.skipped_duplicates.len()
                            ))
                            .size(theme::FONT_CAPTION)
                            .color(p.warning),
                            |ui| {
                                for line in &report.skipped_duplicates {
                                    ui.label(
                                        RichText::new(format!("• {line}"))
                                            .size(theme::FONT_BADGE)
                                            .color(p.text_secondary),
                                    );
                                }
                            },
                        );
                    }
                    if !report.unavailable_mods.is_empty() {
                        ui.collapsing(
                            RichText::new(format!(
                                "{} ({})",
                                i18n::tr("查看未找到适配的 Mod", "Unavailable Mods"),
                                report.unavailable_mods.len()
                            ))
                            .size(theme::FONT_CAPTION)
                            .color(p.text_muted),
                            |ui| {
                                for line in &report.unavailable_mods {
                                    ui.label(
                                        RichText::new(format!("• {line}"))
                                            .size(theme::FONT_BADGE)
                                            .color(p.text_secondary),
                                    );
                                }
                            },
                        );
                    }
                    if !report.gamerules.is_empty() {
                        ui.collapsing(
                            RichText::new(format!(
                                "{} ({})",
                                i18n::tr("推荐进服后执行的平衡 gamerules", "Suggested gamerules"),
                                report.gamerules.len()
                            ))
                            .size(theme::FONT_CAPTION)
                            .color(p.accent),
                            |ui| {
                                for gr in &report.gamerules {
                                    ui.label(
                                        RichText::new(format!(
                                            "/gamerule {} {}  — {}",
                                            gr.rule, gr.value, gr.reason
                                        ))
                                        .size(theme::FONT_BADGE)
                                        .color(p.text_secondary),
                                    );
                                }
                            },
                        );
                    }
                });
                ui.add_space(10.0);

                if action_launch {
                    app.config.selected_version = Some(report.instance_id.clone());
                    app.save_config();
                    app.trigger_launch_game();
                } else if let Some(tab) = action_open_tab {
                    let ctx = ui.ctx().clone();
                    app.config.selected_version = Some(report.instance_id.clone());
                    app.instance_tab = tab;
                    app.switch_page(&ctx, Page::Versions);
                } else if action_export {
                    let ctx = ui.ctx().clone();
                    app.config.selected_version = Some(report.instance_id.clone());
                    app.instance_tab = InstanceTab::Tools;
                    app.show_export_pack = true;
                    app.switch_page(&ctx, Page::Versions);
                }
            }

            // AI 整合包方案蓝图预览与微调
            if let Some(plan) = app.ai_plan.as_mut() {
                has_any = true;
                let mut do_build = false;
                let building = app.ai_building;

                card_frame(ui, |ui| {
                    ui.set_width(ui.available_width());
                    row_right_first(
                        ui,
                        |ui| {
                            loader_badge(ui, plan.loader);
                            pill_badge(
                                ui,
                                &format!("MC {}", plan.mc_version),
                                p.accent,
                                p.accent_soft,
                            );
                            pill_badge(
                                ui,
                                &format!("{} {}MB", i18n::tr("推荐", "RAM"), plan.recommended_ram_mb),
                                p.text_secondary,
                                p.surface_elevated,
                            );
                        },
                        |ui| {
                            ui.label(
                                RichText::new(i18n::tr("整合包蓝图预览", "Modpack Blueprint"))
                                    .size(theme::FONT_SECTION)
                                    .strong()
                                    .color(p.text_primary),
                            );
                        },
                    );
                    ui.add_space(6.0);

                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(i18n::tr("实例名称：", "Instance Name:"))
                                .size(theme::FONT_CAPTION)
                                .color(p.text_secondary),
                        );
                        ui.add(
                            egui::TextEdit::singleline(&mut plan.pack_name)
                                .desired_width(240.0)
                                .font(egui::FontId::proportional(theme::FONT_BODY)),
                        );
                    });
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new(&plan.summary)
                            .size(theme::FONT_CAPTION)
                            .color(p.text_secondary),
                    );
                    if !plan.balance_notes.is_empty() {
                        ui.add_space(3.0);
                        ui.label(
                            RichText::new(format!(
                                "{}: {}",
                                i18n::tr("平衡与路线", "Balance Notes"),
                                plan.balance_notes
                            ))
                            .size(theme::FONT_CAPTION)
                            .color(p.text_muted),
                        );
                    }

                    ui.add_space(8.0);
                    let enabled_count = plan.mods.iter().filter(|m| m.enabled).count();
                    let total_mods = plan.mods.len();
                    let mut select_all = false;
                    let mut clear_all = false;

                    row_right_first(
                        ui,
                        |ui| {
                            if primary_button(
                                ui,
                                !building && enabled_count > 0,
                                if building {
                                    i18n::tr("构建中...", "Building...")
                                } else {
                                    i18n::tr("开始自动下载与构建", "Download & Build")
                                },
                                egui::vec2(150.0, 30.0),
                            )
                            .clicked()
                            {
                                do_build = true;
                            }
                            if ui.small_button(i18n::tr("全不选", "None")).clicked() {
                                clear_all = true;
                            }
                            if ui.small_button(i18n::tr("全选", "All")).clicked() {
                                select_all = true;
                            }
                        },
                        |ui| {
                            ui.label(
                                RichText::new(format!(
                                    "{} ({enabled_count}/{total_mods})",
                                    i18n::tr("拟安装 Mod", "Planned Mods")
                                ))
                                .size(theme::FONT_BODY)
                                .strong()
                                .color(p.text_primary),
                            );
                        },
                    );
                    if select_all {
                        for m in &mut plan.mods {
                            m.enabled = true;
                        }
                    } else if clear_all {
                        for m in &mut plan.mods {
                            m.enabled = false;
                        }
                    }

                    ui.add_space(6.0);
                    for m in &mut plan.mods {
                        sub_card_frame(ui, m.enabled, |ui| {
                            ui.set_width(ui.available_width());
                            row_right_first(
                                ui,
                                |ui| {
                                    if !m.category.is_empty() {
                                        pill_badge(ui, &m.category, p.accent, p.accent_soft);
                                    }
                                    ui.label(
                                        RichText::new(&m.modrinth_query)
                                            .size(theme::FONT_BADGE)
                                            .color(p.text_muted),
                                    );
                                },
                                |ui| {
                                    ui.checkbox(
                                        &mut m.enabled,
                                        RichText::new(&m.name)
                                            .size(theme::FONT_BODY)
                                            .strong()
                                            .color(p.text_primary),
                                    );
                                },
                            );
                            if !m.reason.is_empty() {
                                ui.label(
                                    RichText::new(&m.reason)
                                        .size(theme::FONT_CAPTION)
                                        .color(p.text_secondary),
                                );
                            }
                        });
                        ui.add_space(4.0);
                    }

                    if !plan.options_tweaks.is_empty() || !plan.config_tweaks.is_empty() {
                        ui.add_space(6.0);
                        ui.separator();
                        ui.add_space(4.0);
                        ui.label(
                            RichText::new(format!(
                                "{} (options {} · config {})",
                                i18n::tr("预设配置调优", "Preset Config Tweaks"),
                                plan.options_tweaks.len(),
                                plan.config_tweaks.len()
                            ))
                            .size(theme::FONT_BODY)
                            .strong()
                            .color(p.text_primary),
                        );
                        for t in plan.options_tweaks.iter().chain(plan.config_tweaks.iter()) {
                            ui.label(
                                RichText::new(format!(
                                    "• {} → {} = {} ({})",
                                    t.rel_path, t.key, t.value, t.reason
                                ))
                                .size(theme::FONT_CAPTION)
                                .color(p.text_secondary),
                            );
                        }
                    }

                    if !plan.gamerules.is_empty() {
                        ui.add_space(6.0);
                        ui.label(
                            RichText::new(format!(
                                "{} ({})",
                                i18n::tr("推荐平衡 gamerules", "Suggested gamerules"),
                                plan.gamerules.len()
                            ))
                            .size(theme::FONT_BODY)
                            .strong()
                            .color(p.text_primary),
                        );
                        for g in &plan.gamerules {
                            ui.label(
                                RichText::new(format!(
                                    "• /gamerule {} {} ({})",
                                    g.rule, g.value, g.reason
                                ))
                                .size(theme::FONT_CAPTION)
                                .color(p.text_secondary),
                            );
                        }
                    }
                });

                if do_build {
                    app.trigger_build_ai_modpack();
                }
            }

            if !has_any {
                card_frame(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(
                        RichText::new(i18n::tr(
                            "全自动整合包制作流程",
                            "Automated Modpack Workflow",
                        ))
                        .size(theme::FONT_SECTION)
                        .strong()
                        .color(p.text_primary),
                    );
                    ui.add_space(8.0);
                    for (step, desc) in [
                        (
                            i18n::tr("1. DeepSeek 规划蓝图", "1. Plan Blueprint"),
                            i18n::tr(
                                "依据你的玩法需求、本机内存与 Java 版本，设计 MC 版本、加载器、Mod 清单与平衡建议。",
                                "Designs MC version, loader, mod list & balance notes based on your PC RAM and Java.",
                            ),
                        ),
                        (
                            i18n::tr("2. 自动下载 MC 与加载器", "2. Install MC & Loader"),
                            i18n::tr(
                                "复用启动器安装器自动下载原版 Minecraft 与最新稳定版 Fabric / Forge / NeoForge 并建立独立实例。",
                                "Downloads Minecraft and the latest stable Fabric / Forge / NeoForge into a new instance.",
                            ),
                        ),
                        (
                            i18n::tr("3. 智能匹配与重复检测", "3. Match & Deduplicate Mods"),
                            i18n::tr(
                                "从 Modrinth（可选回退 CurseForge）下载 Mod 与前置依赖；下载前与落盘前双重查重，重复与互斥项自动跳过。",
                                "Fetches mods & deps from Modrinth/CurseForge with pre-download and JAR metadata dedup.",
                            ),
                        ),
                        (
                            i18n::tr("4. 配置与平衡性调优", "4. Tune Configs & Balance"),
                            i18n::tr(
                                "构建期写入预设 options.txt / config/，首次启动后也可一键让 DeepSeek 读取真实 config/ 深度平衡调参。",
                                "Applies initial presets and lets DeepSeek refine real config/ files after first launch.",
                            ),
                        ),
                    ] {
                        sub_card_frame(ui, false, |ui| {
                            ui.set_width(ui.available_width());
                            ui.label(
                                RichText::new(step)
                                    .size(theme::FONT_BODY)
                                    .strong()
                                    .color(p.accent),
                            );
                            ui.label(
                                RichText::new(desc)
                                    .size(theme::FONT_CAPTION)
                                    .color(p.text_secondary),
                            );
                        });
                        ui.add_space(6.0);
                    }
                });
            }
        });
}
