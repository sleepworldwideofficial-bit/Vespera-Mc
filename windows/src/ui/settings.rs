use egui::{Color32, RichText, Stroke};
use std::path::PathBuf;

use crate::app::{LauncherApp, Page};
use crate::config::DownloadSource;
use crate::core::game_config::ConfigTranslateCache;
use crate::core::mods::CfKeyStatus;
use crate::core::translate::TranslationCache;
use crate::ui::theme::{AccentTheme, SurfaceStyle};
use crate::ui::{
    card_frame, i18n, page_header_with_actions, pill_badge, primary_button, row_right_first,
    row_right_first_with, secondary_button, sub_card_frame, theme, truncated_label,
};

/// 启动器外观定制与全局设置页面
pub fn render_settings(app: &mut LauncherApp, ui: &mut egui::Ui) {
    let p = theme::current();

    let has_unsaved = app.game_dir_input.trim() != app.config.game_dir.to_string_lossy().trim()
        || app.java_path_input.trim() != app.config.java_path.trim()
        || app.extra_jvm_input.trim() != app.config.extra_jvm_args.trim()
        || app.cf_key_input.trim() != app.config.curseforge_api_key.trim()
        || app.deepseek_key_input.trim() != app.config.deepseek_api_key.trim()
        || app.ms_client_id_input.trim() != app.config.ms_client_id.trim();

    page_header_with_actions(
        ui,
        i18n::tr("外观与全局设置", "Appearance & Settings"),
        i18n::tr(
            "切换语言、定制色彩主题、优化下载速度、配置游戏路径、Java 与 API 凭据，查看免责声明与反馈邮箱",
            "Switch language, customize themes, speed up downloads, configure game paths, Java, API keys, disclaimer & feedback",
        ),
        |ui| {
            if has_unsaved {
                pill_badge(
                    ui,
                    i18n::tr("有未保存修改", "Unsaved Changes"),
                    p.warning,
                    theme::mix_color(p.surface, p.warning, 0.2),
                );
            }
        },
    );

    egui::ScrollArea::vertical().show(ui, |ui| {
        // 0. 界面语言切换
        card_frame(ui, |ui| {
            ui.set_width(ui.available_width());
            row_right_first_with(
                ui,
                app,
                |ui, app| {
                    for lang in [i18n::Language::EnUs, i18n::Language::ZhCn] {
                        let sel = app.config.language == lang;
                        if ui.selectable_label(sel, lang.display_name()).clicked() && !sel {
                            app.config.language = lang;
                            i18n::set_current(lang);
                            app.save_config();
                        }
                    }
                },
                |ui, _| {
                    ui.label(
                        RichText::new(i18n::tr("界面语言 / Language", "Language / 界面语言"))
                            .size(theme::FONT_SECTION)
                            .strong()
                            .color(p.text_primary),
                    );
                },
            );
        });
        ui.add_space(10.0);

        // 1. 外观与配色定制（实时生效并保存）
        card_frame(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(
                RichText::new(i18n::tr("外观与配色定制", "Appearance & Theme"))
                    .size(theme::FONT_SECTION)
                    .strong()
                    .color(p.text_primary),
            );
            ui.add_space(6.0);

            ui.label(
                RichText::new(i18n::tr("强调色搭配：", "Accent Color:"))
                    .size(theme::FONT_BODY)
                    .color(p.text_secondary),
            );
            let mut accent_changed = false;
            ui.horizontal_wrapped(|ui| {
                for accent in [
                    AccentTheme::Emerald,
                    AccentTheme::Twilight,
                    AccentTheme::Ocean,
                    AccentTheme::Amber,
                    AccentTheme::Rose,
                    AccentTheme::Custom,
                ] {
                    let selected = app.config.accent_theme == accent;
                    let [r, g, b] = accent.preview_rgb(app.config.custom_accent_rgb);
                    let swatch = Color32::from_rgb(r, g, b);

                    let btn_res = ui.horizontal(|ui| {
                        let (dot_rect, dot_resp) =
                            ui.allocate_exact_size(egui::vec2(18.0, 18.0), egui::Sense::click());
                        ui.painter().circle_filled(dot_rect.center(), 8.0, swatch);
                        if selected {
                            ui.painter().circle_stroke(
                                dot_rect.center(),
                                9.5,
                                Stroke::new(1.5_f32, p.text_primary),
                            );
                        }
                        let txt_resp = ui.selectable_label(selected, accent.display_name());
                        dot_resp.clicked() || txt_resp.clicked()
                    });
                    if btn_res.inner && app.config.accent_theme != accent {
                        app.config.accent_theme = accent;
                        accent_changed = true;
                    }
                }
            });

            if app.config.accent_theme == AccentTheme::Custom {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(i18n::tr("自定义 RGB 颜色：", "Custom RGB:"))
                            .size(theme::FONT_BODY)
                            .color(p.text_secondary),
                    );
                    if ui
                        .color_edit_button_srgb(&mut app.config.custom_accent_rgb)
                        .changed()
                    {
                        accent_changed = true;
                    }
                });
            }

            ui.add_space(6.0);
            ui.label(
                RichText::new(i18n::tr("界面底色基调：", "Surface Style:"))
                    .size(theme::FONT_BODY)
                    .color(p.text_secondary),
            );
            ui.horizontal_wrapped(|ui| {
                for style in [
                    SurfaceStyle::Obsidian,
                    SurfaceStyle::Midnight,
                    SurfaceStyle::Slate,
                    SurfaceStyle::Porcelain,
                ] {
                    let sel = app.config.surface_style == style;
                    if ui
                        .selectable_label(sel, style.display_name())
                        .clicked()
                        && !sel
                    {
                        app.config.surface_style = style;
                        accent_changed = true;
                    }
                }
            });

            ui.add_space(4.0);
            if ui
                .checkbox(
                    &mut app.config.enable_animations,
                    i18n::tr(
                        "启用界面流畅动画（淡入切换、极光与星尘、进度流光）",
                        "Enable smooth UI animations (fade, aurora, shimmer progress)",
                    ),
                )
                .changed()
            {
                accent_changed = true;
            }

            if accent_changed {
                app.save_config();
            }
        });

        ui.add_space(10.0);

        // 2. 游戏目录与隔离
        card_frame(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(
                RichText::new(i18n::tr("游戏目录与版本隔离", "Game Directory & Isolation"))
                    .size(theme::FONT_SECTION)
                    .strong()
                    .color(p.text_primary),
            );
            ui.add_space(6.0);

            row_right_first_with(
                ui,
                app,
                |ui, app| {
                    let dir = PathBuf::from(app.game_dir_input.trim());
                    if secondary_button(
                        ui,
                        !app.game_dir_input.trim().is_empty(),
                        i18n::tr("打开目录", "Open Folder"),
                    )
                    .clicked()
                    {
                        app.open_directory(&dir);
                    }
                },
                |ui, app| {
                    ui.label(
                        RichText::new(i18n::tr("Minecraft 目录：", "Minecraft Dir:"))
                            .size(theme::FONT_BODY)
                            .color(p.text_secondary),
                    );
                    ui.add(
                        egui::TextEdit::singleline(&mut app.game_dir_input)
                            .desired_width(ui.available_width()),
                    );
                },
            );
            ui.add_space(4.0);
            if ui
                .checkbox(
                    &mut app.config.isolate_versions,
                    i18n::tr(
                        "开启版本隔离（每个实例独立 mods/saves/shaderpacks/resourcepacks/schematics）",
                        "Enable instance isolation (separate mods/saves/shaders/packs/schematics per version)",
                    ),
                )
                .changed()
            {
                app.save_config();
            }
        });

        ui.add_space(10.0);

        // 3. Java 与内存设置
        card_frame(ui, |ui| {
            ui.set_width(ui.available_width());
            row_right_first(
                ui,
                |ui| {
                    if secondary_button(ui, true, i18n::tr("重新扫描 Java", "Rescan Java")).clicked()
                    {
                        app.trigger_scan_java();
                    }
                    let ctx = ui.ctx().clone();
                    if secondary_button(ui, true, i18n::tr("性能优化中心", "Performance")).clicked() {
                        app.switch_page(&ctx, Page::Performance);
                    }
                },
                |ui| {
                    truncated_label(
                        ui,
                        i18n::tr("Java 与启动参数", "Java & Launch Args"),
                        theme::FONT_SECTION,
                        p.text_primary,
                        true,
                    );
                },
            );
            ui.add_space(6.0);

            if ui
                .checkbox(
                    &mut app.config.java_auto,
                    i18n::tr(
                        "根据 MC 版本自动选择最佳 Java（推荐）",
                        "Auto-select optimal Java for each Minecraft version (Recommended)",
                    ),
                )
                .changed()
            {
                app.save_config();
            }

            if !app.config.java_auto {
                let input_w = (ui.available_width() - 140.0).clamp(180.0, 520.0);
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(i18n::tr("手动 Java 路径：", "Java Path:"))
                            .size(theme::FONT_BODY)
                            .color(p.text_secondary),
                    );
                    ui.add(
                        egui::TextEdit::singleline(&mut app.java_path_input)
                            .hint_text("/Library/Java/JavaVirtualMachines/.../bin/java")
                            .desired_width(input_w),
                    );
                });
                if !app.javas.is_empty() {
                    let combo_w = (ui.available_width() - 170.0).clamp(180.0, 500.0);
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(i18n::tr("快速填入已扫描 Java：", "Pick Detected:"))
                                .size(theme::FONT_BODY)
                                .color(p.text_secondary),
                        );
                        egui::ComboBox::from_id_salt("settings_java_combo")
                            .width(combo_w)
                            .selected_text(i18n::tr("选择本机 Java", "Select Java"))
                            .show_ui(ui, |ui| {
                                for j in &app.javas {
                                    if ui.selectable_label(false, j.display_label()).clicked() {
                                        app.java_path_input =
                                            j.path.to_string_lossy().into_owned();
                                    }
                                }
                            });
                    });
                }
            }

            ui.add_space(6.0);
            let max_cap = app.system_memory_mb.saturating_sub(1024).max(4096);
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(i18n::tr("最小内存 (MB)：", "Min RAM (MB):"))
                        .size(theme::FONT_BODY)
                        .color(p.text_secondary),
                );
                ui.add(
                    egui::Slider::new(&mut app.config.min_memory_mb, 256..=max_cap).step_by(256.0),
                );
            });
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(i18n::tr("最大内存 (MB)：", "Max RAM (MB):"))
                        .size(theme::FONT_BODY)
                        .color(p.text_secondary),
                );
                ui.add(
                    egui::Slider::new(&mut app.config.max_memory_mb, 512..=max_cap).step_by(256.0),
                );
            });
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new(i18n::tr("游戏窗口分辨率：", "Window Size:"))
                        .size(theme::FONT_BODY)
                        .color(p.text_secondary),
                );
                ui.add(egui::DragValue::new(&mut app.config.window_width).range(640..=3840));
                ui.label(RichText::new("×").size(theme::FONT_BODY));
                ui.add(egui::DragValue::new(&mut app.config.window_height).range(480..=2160));
            });

            let jvm_w = (ui.available_width() - 140.0).clamp(180.0, 520.0);
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(i18n::tr("额外 JVM 参数：", "Extra JVM Args:"))
                        .size(theme::FONT_BODY)
                        .color(p.text_secondary),
                );
                ui.add(
                    egui::TextEdit::singleline(&mut app.extra_jvm_input)
                        .hint_text(i18n::tr("例如 -XX:+UseG1GC", "e.g. -XX:+UseG1GC"))
                        .desired_width(jvm_w),
                );
            });
            ui.label(
                RichText::new(format!(
                    "{}: {}",
                    i18n::tr("当前帧率优化预设", "Current GC preset"),
                    app.config.perf_preset.display_name()
                ))
                .size(theme::FONT_CAPTION)
                .color(p.text_muted),
            );
        });

        ui.add_space(10.0);

        // 4. 下载策略、自动翻译与 API 凭据
        card_frame(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(
                RichText::new(i18n::tr(
                    "下载策略、自动翻译与 API 凭据",
                    "Downloads, Translation & API Keys",
                ))
                .size(theme::FONT_SECTION)
                .strong()
                .color(p.text_primary),
            );
            ui.add_space(6.0);

            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new(i18n::tr("MC 本体下载源：", "Minecraft Download Source:"))
                        .size(theme::FONT_BODY)
                        .color(p.text_secondary),
                );
                ui.radio_value(
                    &mut app.config.download_source,
                    DownloadSource::Auto,
                    i18n::tr("自动测速择优（推荐）", "Auto Fastest (Recommended)"),
                );
                ui.radio_value(
                    &mut app.config.download_source,
                    DownloadSource::Bmclapi,
                    i18n::tr("BMCLAPI 国内镜像", "BMCLAPI Mirror"),
                );
                ui.radio_value(
                    &mut app.config.download_source,
                    DownloadSource::Official,
                    i18n::tr("官方源", "Official"),
                );
            });
            if let Some(probed) = app.mc_source_probed {
                ui.label(
                    RichText::new(format!(
                        "{}: {}",
                        i18n::tr("当前实测最快 MC 节点", "Fastest probed MC source"),
                        probed.display_name()
                    ))
                    .size(theme::FONT_BADGE)
                    .color(p.accent),
                );
            }

            row_right_first_with(
                ui,
                app,
                |ui, app| {
                    if secondary_button(
                        ui,
                        !app.speed_probing,
                        if app.speed_probing {
                            i18n::tr("测速中...", "Probing...")
                        } else {
                            i18n::tr("测速 Mod 节点", "Probe Mod CDN")
                        },
                    )
                    .clicked()
                    {
                        app.trigger_probe_speed();
                    }
                },
                |ui, app| {
                    if ui
                        .checkbox(
                            &mut app.config.fastest_mod_source_auto,
                            i18n::tr(
                                "Mod 下载自动测速选择最快源（MCIM / Modrinth）",
                                "Auto-pick fastest mod mirror (MCIM / Modrinth)",
                            ),
                        )
                        .changed()
                    {
                        app.save_config();
                    }
                },
            );

            ui.add_space(2.0);
            row_right_first_with(
                ui,
                app,
                |ui, app| {
                    if secondary_button(ui, true, i18n::tr("清除翻译缓存", "Clear Cache")).clicked()
                    {
                        TranslationCache::clear_disk();
                        app.translated_descs.clear();
                        app.show_toast(
                            false,
                            i18n::tr("已清空本地中文翻译缓存", "Description translation cache cleared"),
                        );
                    }
                },
                |ui, app| {
                    if ui
                        .checkbox(
                            &mut app.config.auto_translate_desc,
                            i18n::tr(
                                "自动翻译内容简介为简体中文（MCIM + 本地缓存）",
                                "Auto-translate descriptions to Simplified Chinese (cached)",
                            ),
                        )
                        .changed()
                    {
                        app.save_config();
                        if app.config.auto_translate_desc && !app.mod_results.is_empty() {
                            let res = app.mod_results.clone();
                            app.trigger_translate_results(&res);
                        }
                    }
                },
            );

            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(i18n::tr("并发下载数：", "Concurrency:"))
                        .size(theme::FONT_BODY)
                        .color(p.text_secondary),
                );
                ui.add(egui::Slider::new(
                    &mut app.config.max_concurrent_downloads,
                    4..=64,
                ));
            });
            ui.label(
                RichText::new(i18n::tr(
                    "≥ 4MB 且支持 Range 的大文件自动启用 6 分片多线程并发下载",
                    "Files ≥ 4MB supporting Range automatically download in 6 parallel chunks",
                ))
                .size(theme::FONT_BADGE)
                .color(p.text_muted),
            );

            ui.add_space(6.0);
            row_right_first_with(
                ui,
                app,
                |ui, app| {
                    if secondary_button(
                        ui,
                        !app.cf_key_testing && !app.cf_key_input.trim().is_empty(),
                        if app.cf_key_testing {
                            i18n::tr("检测中...", "Testing...")
                        } else {
                            i18n::tr("测试 API Key", "Test Key")
                        },
                    )
                    .clicked()
                    {
                        app.trigger_test_cf_key();
                    }
                },
                |ui, app| {
                    ui.label(
                        RichText::new("CurseForge API Key:")
                            .size(theme::FONT_BODY)
                            .color(p.text_secondary),
                    );
                    ui.add(
                        egui::TextEdit::singleline(&mut app.cf_key_input)
                            .password(true)
                            .hint_text(i18n::tr(
                                "选填：仅 CurseForge 搜索下载需要",
                                "Optional: for CurseForge downloads",
                            ))
                            .desired_width(ui.available_width()),
                    );
                },
            );

            if let Some(status) = &app.cf_key_status {
                ui.add_space(4.0);
                match status {
                    CfKeyStatus::FullAccess => {
                        pill_badge(
                            ui,
                            i18n::tr("✓ API Key 全部接口权限正常", "✓ API Key full access OK"),
                            p.success,
                            p.accent_soft,
                        );
                    }
                    CfKeyStatus::SearchRestricted => {
                        pill_badge(
                            ui,
                            i18n::tr(
                                "⚠ Key 有效，但服务端禁止 /v1/mods/search",
                                "⚠ Key valid, but /v1/mods/search restricted",
                            ),
                            p.warning,
                            theme::mix_color(p.surface, p.warning, 0.2),
                        );
                        ui.add(
                            egui::Label::new(
                                RichText::new(i18n::tr(
                                    "可查询详情与下载文件，但关键词搜索返回 403。可输入数字 Project ID、留空看热门或切换 Modrinth。",
                                    "Details and downloads work, but search returned 403. Use numeric Project ID, blank for featured, or switch to Modrinth.",
                                ))
                                .size(theme::FONT_CAPTION)
                                .color(p.text_secondary),
                            )
                            .wrap(),
                        );
                    }
                    CfKeyStatus::Invalid(msg) => {
                        pill_badge(
                            ui,
                            &format!("✗ {}: {msg}", i18n::tr("Key 无效", "Invalid Key")),
                            p.danger,
                            theme::mix_color(p.surface, p.danger, 0.2),
                        );
                    }
                    CfKeyStatus::NetworkError(msg) => {
                        pill_badge(
                            ui,
                            &format!("⚠ {}: {msg}", i18n::tr("网络异常", "Network error")),
                            p.warning,
                            theme::mix_color(p.surface, p.warning, 0.2),
                        );
                    }
                }
            }

            ui.add_space(6.0);
            row_right_first_with(
                ui,
                app,
                |ui, app| {
                    if secondary_button(ui, true, i18n::tr("清除配置翻译缓存", "Clear AI Cache"))
                        .clicked()
                    {
                        ConfigTranslateCache::clear_disk();
                        app.config_translations.clear();
                        app.show_toast(
                            false,
                            i18n::tr(
                                "已清空 DeepSeek 配置文件翻译缓存",
                                "DeepSeek config translation cache cleared",
                            ),
                        );
                    }
                },
                |ui, app| {
                    ui.label(
                        RichText::new("DeepSeek API Key:")
                            .size(theme::FONT_BODY)
                            .color(p.text_secondary),
                    );
                    ui.add(
                        egui::TextEdit::singleline(&mut app.deepseek_key_input)
                            .password(true)
                            .hint_text(i18n::tr(
                                "选填：用于 AI 整合包与配置项翻译",
                                "Optional: for AI Modpack & config translation",
                            ))
                            .desired_width(ui.available_width()),
                    );
                },
            );

            ui.label(
                RichText::new(i18n::tr(
                    "提示：API Key 仅保存在本机配置文件中，绝不会上传到第三方服务器。",
                    "Note: API keys are stored locally only and never sent to third-party servers.",
                ))
                .size(theme::FONT_CAPTION)
                .color(p.text_muted),
            );
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(i18n::tr(
                        "自定义微软 Client ID：",
                        "Custom Microsoft Client ID:",
                    ))
                    .size(theme::FONT_BODY)
                    .color(p.text_secondary),
                );
                ui.add(
                    egui::TextEdit::singleline(&mut app.ms_client_id_input)
                        .hint_text(i18n::tr("选填：仅使用设备码登录时需要", "Optional: device code flow only"))
                        .desired_width((ui.available_width() - 8.0).max(160.0)),
                );
            });
        });

        ui.add_space(10.0);

        // 5. 关于、免责声明与反馈邮箱
        card_frame(ui, |ui| {
            ui.set_width(ui.available_width());
            row_right_first(
                ui,
                |ui| {
                    pill_badge(ui, i18n::APP_VERSION_TAG, p.accent, p.accent_soft);
                },
                |ui| {
                    ui.label(
                        RichText::new(i18n::tr(
                            "关于 Vespera · 免责声明与意见反馈",
                            "About Vespera · Disclaimer & Feedback",
                        ))
                        .size(theme::FONT_SECTION)
                        .strong()
                        .color(p.text_primary),
                    );
                },
            );
            ui.add_space(6.0);
            for (zh, en) in i18n::disclaimer_paragraphs() {
                sub_card_frame(ui, false, |ui| {
                    ui.set_width(ui.available_width());
                    ui.add(
                        egui::Label::new(
                            RichText::new(i18n::tr(zh, en))
                                .size(theme::FONT_CAPTION)
                                .color(p.text_secondary),
                        )
                        .wrap(),
                    );
                });
                ui.add_space(4.0);
            }
            ui.add_space(4.0);
            let mut copy_email = false;
            let mut open_mail = false;
            row_right_first(
                ui,
                |ui| {
                    if secondary_button(
                        ui,
                        true,
                        i18n::tr("发送反馈邮件", "Send Feedback Email"),
                    )
                    .clicked()
                    {
                        open_mail = true;
                    }
                    if secondary_button(ui, true, i18n::tr("复制邮箱", "Copy Email")).clicked() {
                        copy_email = true;
                    }
                },
                |ui| {
                    ui.label(
                        RichText::new(format!(
                            "{}: {}",
                            i18n::tr("反馈邮箱", "Feedback Email"),
                            i18n::FEEDBACK_EMAIL
                        ))
                        .size(theme::FONT_BODY)
                        .strong()
                        .color(p.accent),
                    );
                },
            );
            if copy_email {
                ui.ctx().copy_text(i18n::FEEDBACK_EMAIL.to_string());
                app.show_toast(
                    false,
                    i18n::tr("已复制反馈邮箱", "Feedback email copied"),
                );
            }
            if open_mail {
                app.open_mailto_feedback();
            }
        });

        ui.add_space(14.0);
        if primary_button(
            ui,
            true,
            i18n::tr("保存全部设置", "Save All Settings"),
            egui::vec2(160.0, 38.0),
        )
        .clicked()
        {
            let trimmed_dir = app.game_dir_input.trim();
            if !trimmed_dir.is_empty() {
                app.config.game_dir = PathBuf::from(trimmed_dir);
            }
            app.config.java_path = app.java_path_input.trim().to_string();
            app.config.extra_jvm_args = app.extra_jvm_input.trim().to_string();
            app.config.curseforge_api_key = app.cf_key_input.trim().to_string();
            app.config.deepseek_api_key = app.deepseek_key_input.trim().to_string();
            app.config.ms_client_id = app.ms_client_id_input.trim().to_string();
            if app.config.max_memory_mb < app.config.min_memory_mb {
                app.config.max_memory_mb = app.config.min_memory_mb;
            }
            app.save_config();
            app.trigger_scan_versions();
            app.trigger_refresh_local_mods();
            app.trigger_refresh_local_shaders();
            app.trigger_refresh_local_schematics();
            app.trigger_refresh_worlds();
            app.show_toast(false, i18n::tr("设置已保存", "Settings saved"));
        }
    });
}
