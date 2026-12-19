use egui::{RichText, Rounding, Stroke};

use crate::app::{LauncherApp, Page};
use crate::model::loader::LoaderKind;
use crate::model::mods::{
    calc_total_pages, categories_for, find_category, ContentKind, ModDependencyType, ModPlatform,
    ModSearchResult, SCHEMATIC_CATEGORIES,
};
use crate::ui::{
    draw_content_icon, format_bytes, format_downloads, i18n, pill_badge, primary_button,
    row_right_first, row_right_first_with, search_text_edit, secondary_button, sub_card_frame,
    theme, truncated_label, two_column_split_with,
};

/// 紧凑版卡片容器（仅用于内容下载中心以释放更多垂直列表浏览空间）
fn compact_card(ui: &mut egui::Ui, add_contents: impl FnOnce(&mut egui::Ui)) {
    let p = theme::current();
    egui::Frame::none()
        .fill(p.surface)
        .stroke(Stroke::new(1.0_f32, p.border))
        .rounding(Rounding::same(12.0))
        .inner_margin(egui::Margin::symmetric(12.0, 9.0))
        .show(ui, add_contents);
}

fn compact_btn(
    ui: &mut egui::Ui,
    enabled: bool,
    selected: bool,
    label: &str,
    min_size: egui::Vec2,
    rounding: f32,
) -> egui::Response {
    let p = theme::current();
    let btn = egui::Button::new(
        RichText::new(label)
            .size(theme::FONT_CAPTION)
            .strong()
            .color(if !enabled {
                p.text_muted
            } else if selected {
                p.accent_text
            } else {
                p.text_primary
            }),
    )
    .fill(if selected {
        p.accent
    } else {
        p.surface_elevated
    })
    .stroke(Stroke::new(
        1.0_f32,
        if selected { p.accent } else { p.border },
    ))
    .rounding(Rounding::same(rounding))
    .min_size(min_size);
    ui.add_enabled(enabled, btn)
}

/// Vespera 内容下载中心（支持 Mod / 光影包 / 整合包 / 世界地图，高密度结果列表、翻页、图标与自动翻译）
pub fn render_download_mods(app: &mut LauncherApp, ui: &mut egui::Ui) {
    let p = theme::current();

    // 0. 清晰两行顶栏：第 1 行左标题 / 右平台切换；第 2 行独立放全部内容分类胶囊（彻底避免中文折行重叠）
    row_right_first_with(
        ui,
        app,
        |ui, app| {
            if app.content_kind == ContentKind::Schematic {
                pill_badge(ui, "MineMev", p.accent, p.accent_soft);
            } else {
                for plat in [ModPlatform::CurseForge, ModPlatform::Modrinth] {
                    let selected = app.mod_platform == plat;
                    let btn = egui::Button::new(
                        RichText::new(plat.display_name())
                            .size(theme::FONT_BODY)
                            .strong()
                            .color(if selected { p.accent } else { p.text_secondary }),
                    )
                    .fill(if selected {
                        p.accent_soft
                    } else {
                        p.surface_elevated
                    })
                    .stroke(Stroke::new(
                        1.0_f32,
                        if selected { p.accent } else { p.border },
                    ))
                    .rounding(Rounding::same(99.0))
                    .min_size(egui::vec2(86.0, 26.0));
                    if ui.add(btn).clicked() && !selected {
                        app.mod_platform = plat;
                        app.mod_notice = None;
                        app.mod_results.clear();
                        app.mod_page = 0;
                        app.mod_total_hits = 0;
                        app.mod_category_filter = None;
                        if plat == ModPlatform::CurseForge && app.mod_page_size > 50 {
                            app.mod_page_size = 50;
                        }
                        app.selected_mod = None;
                        app.selected_mod_versions.clear();
                    }
                }
            }
        },
        |ui, _| {
            truncated_label(
                ui,
                i18n::tr("内容下载中心", "Downloads"),
                theme::FONT_TITLE,
                p.text_primary,
                true,
            );
        },
    );
    ui.add_space(4.0);
    ui.horizontal_wrapped(|ui| {
        for kind in [
            ContentKind::Mod,
            ContentKind::Shader,
            ContentKind::ResourcePack,
            ContentKind::Modpack,
            ContentKind::World,
            ContentKind::Schematic,
        ] {
            let selected = app.content_kind == kind;
            let btn = egui::Button::new(
                RichText::new(kind.display_name())
                    .size(theme::FONT_CAPTION)
                    .strong()
                    .color(if selected {
                        p.accent_text
                    } else {
                        p.text_primary
                    }),
            )
            .fill(if selected { p.accent } else { p.surface })
            .stroke(Stroke::new(
                1.0_f32,
                if selected { p.accent } else { p.border },
            ))
            .rounding(Rounding::same(99.0))
            .min_size(egui::vec2(70.0, 24.0));
            if ui.add(btn).clicked() && !selected {
                app.content_kind = kind;
                app.mod_notice = None;
                app.mod_results.clear();
                app.mod_page = 0;
                app.mod_total_hits = 0;
                app.mod_category_filter = None;
                app.selected_mod = None;
                app.selected_mod_versions.clear();
                if kind == ContentKind::World && app.mod_platform == ModPlatform::Modrinth {
                    app.mod_platform = ModPlatform::CurseForge;
                    if app.mod_page_size > 50 {
                        app.mod_page_size = 50;
                    }
                } else if kind == ContentKind::Schematic && app.schematic_results.is_empty() {
                    app.trigger_search_schematics_page(0);
                }
            }
        }
    });
    ui.add_space(6.0);

    if app.content_kind == ContentKind::Schematic {
        render_schematics_browser(app, ui);
        return;
    }

    // 1. 合并顶部工具卡片（第 1 行搜索/筛选/每页数量；第 2 行安装目标/快捷入口）
    compact_card(ui, |ui| {
        ui.set_width(ui.available_width());
        let mut enter_pressed = false;

        ui.horizontal_wrapped(|ui| {
            let hint = match (app.content_kind, app.mod_platform) {
                (ContentKind::Shader, ModPlatform::Modrinth) => "Complementary / BSL / Solas",
                (ContentKind::Shader, ModPlatform::CurseForge) => {
                    i18n::tr("光影名或数字 ID，留空看热门", "Name or numeric ID")
                }
                (ContentKind::ResourcePack, ModPlatform::Modrinth) => "Faithful / Fresh Animations",
                (ContentKind::ResourcePack, ModPlatform::CurseForge) => {
                    i18n::tr("资源包名或数字 ID，留空看热门", "Pack name or numeric ID")
                }
                (ContentKind::Modpack, ModPlatform::Modrinth) => "Fabulously Optimized / Cobblemon",
                (ContentKind::World, _) => i18n::tr("地图关键词或 ID，留空看热门", "Map keyword or ID"),
                (_, ModPlatform::CurseForge) => {
                    i18n::tr("关键词或数字 ID（如 238222）", "Keyword or ID (e.g. 238222)")
                }
                (_, ModPlatform::Modrinth) => {
                    i18n::tr("输入关键词（如 sodium / jei）", "Keyword (e.g. sodium / jei)")
                }
            };
            ui.label(
                RichText::new(i18n::tr("搜索：", "Search:"))
                    .size(theme::FONT_BODY)
                    .color(p.text_secondary),
            );
            let query_w = (ui.available_width() * 0.22).clamp(130.0, 210.0);
            let resp = search_text_edit(ui, &mut app.mod_query, hint, query_w);
            enter_pressed = resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));

            if app.content_kind != ContentKind::World {
                ui.label(
                    RichText::new("MC:")
                        .size(theme::FONT_BODY)
                        .color(p.text_secondary),
                );
                ui.add(
                    egui::TextEdit::singleline(&mut app.mod_mc_filter)
                        .hint_text(i18n::tr("1.20.1 / 留空", "1.20.1 / Any"))
                        .desired_width(86.0),
                );
            }

            if app.content_kind == ContentKind::Shader {
                ui.label(
                    RichText::new(i18n::tr("管线：", "Pipeline:"))
                        .size(theme::FONT_BODY)
                        .color(p.text_secondary),
                );
                let cur_sh = app
                    .shader_loader_filter
                    .as_deref()
                    .unwrap_or_else(|| i18n::tr("全部", "All"));
                egui::ComboBox::from_id_salt("shader_loader_filter_combo")
                    .width(86.0)
                    .selected_text(cur_sh)
                    .show_ui(ui, |ui| {
                        if ui
                            .selectable_label(
                                app.shader_loader_filter.is_none(),
                                i18n::tr("全部", "All"),
                            )
                            .clicked()
                        {
                            app.shader_loader_filter = None;
                        }
                        for (slug, lbl) in [("iris", "Iris"), ("optifine", "OptiFine")] {
                            if ui
                                .selectable_label(
                                    app.shader_loader_filter.as_deref() == Some(slug),
                                    lbl,
                                )
                                .clicked()
                            {
                                app.shader_loader_filter = Some(slug.to_string());
                            }
                        }
                    });
            } else if app.content_kind != ContentKind::World
                && app.content_kind != ContentKind::ResourcePack
            {
                ui.label(
                    RichText::new(i18n::tr("加载器：", "Loader:"))
                        .size(theme::FONT_BODY)
                        .color(p.text_secondary),
                );
                let cur_loader = app
                    .mod_loader_filter
                    .map(|l| l.display_name())
                    .unwrap_or_else(|| i18n::tr("全部", "All"));
                egui::ComboBox::from_id_salt("mod_loader_filter_combo")
                    .width(96.0)
                    .selected_text(cur_loader)
                    .show_ui(ui, |ui| {
                        if ui
                            .selectable_label(
                                app.mod_loader_filter.is_none(),
                                i18n::tr("全部", "All"),
                            )
                            .clicked()
                        {
                            app.mod_loader_filter = None;
                        }
                        for ld in [LoaderKind::Fabric, LoaderKind::Forge, LoaderKind::NeoForge] {
                            if ui
                                .selectable_label(app.mod_loader_filter == Some(ld), ld.display_name())
                                .clicked()
                            {
                                app.mod_loader_filter = Some(ld);
                            }
                        }
                    });
            }

            let cats = categories_for(app.content_kind, app.mod_platform);
            if !cats.is_empty() {
                ui.label(
                    RichText::new(i18n::tr("分类：", "Category:"))
                        .size(theme::FONT_BODY)
                        .color(p.text_secondary),
                );
                let cur_cat_lbl = app
                    .mod_category_filter
                    .as_deref()
                    .and_then(|id| find_category(app.content_kind, id))
                    .map(|c| c.display_label())
                    .unwrap_or_else(|| i18n::tr("全部", "All"));
                let mut cat_changed = false;
                egui::ComboBox::from_id_salt("mod_category_filter_combo")
                    .width(104.0)
                    .selected_text(cur_cat_lbl)
                    .show_ui(ui, |ui| {
                        if ui
                            .selectable_label(
                                app.mod_category_filter.is_none(),
                                i18n::tr("全部", "All"),
                            )
                            .clicked()
                            && app.mod_category_filter.is_some()
                        {
                            app.mod_category_filter = None;
                            cat_changed = true;
                        }
                        for cat in cats {
                            let is_sel = app.mod_category_filter.as_deref() == Some(cat.id);
                            if ui.selectable_label(is_sel, cat.display_label()).clicked() && !is_sel {
                                app.mod_category_filter = Some(cat.id.to_string());
                                cat_changed = true;
                            }
                        }
                    });
                if cat_changed && !app.mod_results.is_empty() && !app.mod_searching {
                    app.trigger_search_mods_page(0);
                }
            }

            ui.label(
                RichText::new(i18n::tr("每页：", "Per Page:"))
                    .size(theme::FONT_BODY)
                    .color(p.text_secondary),
            );
            let page_sizes: &[usize] = match app.mod_platform {
                ModPlatform::Modrinth => &[25, 50, 100],
                ModPlatform::CurseForge => &[25, 50],
            };
            let mut size_changed = false;
            egui::ComboBox::from_id_salt("mod_page_size_combo")
                .width(68.0)
                .selected_text(format!("{} {}", app.mod_page_size, i18n::tr("条", "")))
                .show_ui(ui, |ui| {
                    for &sz in page_sizes {
                        if ui
                            .selectable_label(
                                app.mod_page_size == sz,
                                format!("{sz} {}", i18n::tr("条", "")),
                            )
                            .clicked()
                            && app.mod_page_size != sz
                        {
                            app.mod_page_size = sz;
                            size_changed = true;
                        }
                    }
                });
            if size_changed && !app.mod_results.is_empty() && !app.mod_searching {
                app.trigger_search_mods_page(0);
            }

            if ui
                .checkbox(
                    &mut app.config.auto_translate_desc,
                    i18n::tr("自动翻译", "Auto-Translate"),
                )
                .changed()
            {
                app.save_config();
                if app.config.auto_translate_desc && !app.mod_results.is_empty() {
                    let res = app.mod_results.clone();
                    app.trigger_translate_results(&res);
                }
            }

            let search_btn_lbl = if app.mod_searching {
                i18n::tr("搜索中...", "Searching...")
            } else {
                match app.content_kind {
                    ContentKind::Mod => i18n::tr("搜索模组", "Search"),
                    ContentKind::Shader => i18n::tr("搜索光影", "Search"),
                    ContentKind::ResourcePack => i18n::tr("搜索资源包", "Search"),
                    ContentKind::Modpack => i18n::tr("搜索整合包", "Search"),
                    ContentKind::World => i18n::tr("搜索世界", "Search"),
                    ContentKind::Schematic => i18n::tr("搜索投影", "Search"),
                }
            };
            if (primary_button(ui, !app.mod_searching, search_btn_lbl, egui::vec2(88.0, 28.0))
                .clicked()
                || enter_pressed)
                && !app.mod_searching
            {
                app.trigger_search_mods();
            }
        });

        ui.add_space(4.0);
        let target_dir = app.current_content_target_dir();

        if app.content_kind == ContentKind::Modpack {
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new(i18n::tr("安装模式：", "Install Mode:"))
                        .size(theme::FONT_CAPTION)
                        .strong()
                        .color(p.text_primary),
                );
                ui.label(
                    RichText::new(i18n::tr(
                        "下载后自动解压新建独立实例（自动补全对应 MC 与加载器）",
                        "Downloads and extracts into a new standalone instance automatically",
                    ))
                    .size(theme::FONT_CAPTION)
                    .color(p.text_secondary),
                );
                if ui
                    .small_button(i18n::tr("+ 导入本地整合包 (.mrpack/.zip)", "+ Import .mrpack/.zip"))
                    .clicked()
                {
                    app.trigger_pick_modpack_file();
                }
                if ui
                    .small_button(i18n::tr("打开 modpacks 目录", "Open modpacks/"))
                    .clicked()
                {
                    let mp = app.config.modpacks_dir();
                    app.open_directory(&mp);
                }
            });
        } else {
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new(i18n::tr("安装目标：", "Target:"))
                        .size(theme::FONT_CAPTION)
                        .strong()
                        .color(p.text_primary),
                );

                let current_text = app
                    .mod_target_version
                    .clone()
                    .unwrap_or_else(|| i18n::tr("全局共享目录", "Global Folder").to_string());
                let mut picked_target: Option<Option<String>> = None;

                egui::ComboBox::from_id_salt("mod_target_version_combo")
                    .width(200.0)
                    .selected_text(current_text)
                    .show_ui(ui, |ui| {
                        for ver in &app.installed_versions {
                            let is_sel =
                                app.mod_target_version.as_deref() == Some(ver.id.as_str());
                            if ui
                                .selectable_label(
                                    is_sel,
                                    format!("{} [{}]", ver.id, ver.loader_kind.display_name()),
                                )
                                .clicked()
                            {
                                picked_target = Some(Some(ver.id.clone()));
                            }
                        }
                        if ui
                            .selectable_label(
                                app.mod_target_version.is_none(),
                                i18n::tr("全局共享目录", "Global Folder"),
                            )
                            .clicked()
                        {
                            picked_target = Some(None);
                        }
                    });

                if let Some(new_target) = picked_target {
                    app.mod_target_version = new_target.clone();
                    if let Some(vid) = new_target {
                        app.sync_mod_filters_from_version(&vid);
                    }
                }

                let open_lbl = match app.content_kind {
                    ContentKind::Shader => i18n::tr("打开 shaderpacks", "Open shaderpacks/"),
                    ContentKind::ResourcePack => i18n::tr("打开 resourcepacks", "Open resourcepacks/"),
                    ContentKind::World => i18n::tr("打开 saves", "Open saves/"),
                    ContentKind::Schematic => i18n::tr("打开 schematics", "Open schematics/"),
                    _ => i18n::tr("打开 mods", "Open mods/"),
                };
                if ui.small_button(open_lbl).clicked() {
                    app.open_directory(&target_dir);
                }

                if app.content_kind == ContentKind::Shader {
                    if let Some(vid) = app.mod_target_version.as_deref() {
                        if let Some(ver) = app.installed_versions.iter().find(|v| v.id == vid) {
                            match ver.loader_kind {
                                LoaderKind::Fabric | LoaderKind::NeoForge => {
                                    if ui
                                        .small_button(i18n::tr("一键安装 Iris 光影引擎", "Install Iris"))
                                        .clicked()
                                    {
                                        app.trigger_install_perf_mods(vec!["iris".to_string()]);
                                    }
                                }
                                LoaderKind::Forge => {
                                    if ui
                                        .small_button(i18n::tr("一键安装 Oculus 光影引擎", "Install Oculus"))
                                        .clicked()
                                    {
                                        app.trigger_install_perf_mods(vec!["oculus".to_string()]);
                                    }
                                }
                                LoaderKind::Vanilla => {}
                            }
                        }
                    }
                } else if app.content_kind == ContentKind::World
                    && ui
                        .small_button(i18n::tr("+ 本地导入世界 (.zip)", "+ Import World (.zip)"))
                        .clicked()
                {
                    app.trigger_pick_and_import_world();
                }

                truncated_label(
                    ui,
                    &format!("{}: {}", i18n::tr("路径", "Path"), target_dir.display()),
                    theme::FONT_CAPTION,
                    p.text_muted,
                    false,
                );
            });

            if let Some(vid) = app.mod_target_version.clone() {
                if !app.config.isolate_versions {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            RichText::new(i18n::tr(
                                "⚠ 未开启“版本隔离”，启动仅读取全局目录：",
                                "⚠ Instance isolation is off; launch reads global folder:",
                            ))
                            .size(theme::FONT_CAPTION)
                            .color(p.warning),
                        );
                        if ui
                            .small_button(i18n::tr("一键开启版本隔离", "Enable Isolation"))
                            .clicked()
                        {
                            app.config.isolate_versions = true;
                            app.save_config();
                            app.show_toast(
                                false,
                                i18n::tr("已开启版本隔离", "Instance isolation enabled"),
                            );
                        }
                    });
                }
                if app.content_kind != ContentKind::World
                    && app.content_kind != ContentKind::ResourcePack
                    && app
                        .installed_versions
                        .iter()
                        .find(|v| v.id == vid)
                        .is_some_and(|v| v.loader_kind == LoaderKind::Vanilla)
                {
                    let tip = if app.content_kind == ContentKind::Shader {
                        i18n::tr(
                            "ℹ 原版无法直接开启光影，请使用 Fabric + Iris 或 Forge/NeoForge + Oculus 版本。",
                            "ℹ Vanilla cannot use shaders directly. Use Fabric+Iris or Forge/NeoForge+Oculus.",
                        )
                    } else {
                        i18n::tr(
                            "ℹ 所选版本为原版 Minecraft，需 Fabric / Forge / NeoForge 才能加载 Mod。",
                            "ℹ Vanilla cannot load mods. Select Fabric / Forge / NeoForge.",
                        )
                    };
                    truncated_label(ui, tip, theme::FONT_CAPTION, p.warning, false);
                }
            }

            if app.content_kind == ContentKind::World {
                ui.add_space(3.0);
                row_right_first_with(
                    ui,
                    app,
                    |ui, app| {
                        if secondary_button(
                            ui,
                            !app.content_url_input.trim().is_empty(),
                            i18n::tr("直链下载导入世界", "Download World URL"),
                        )
                        .clicked()
                        {
                            let url = app.content_url_input.clone();
                            app.trigger_download_world_from_url(url, "url_world.zip".to_string());
                        }
                    },
                    |ui, app| {
                        ui.label(
                            RichText::new(i18n::tr("世界直链：", "World URL:"))
                                .size(theme::FONT_CAPTION),
                        );
                        ui.add(
                            egui::TextEdit::singleline(&mut app.content_url_input)
                                .hint_text(i18n::tr(
                                    "粘贴世界地图 .zip 直链 URL，自动下载解压到 saves/",
                                    "Paste a .zip world URL to extract into saves/",
                                ))
                                .desired_width(ui.available_width()),
                        );
                    },
                );
            }
        }

        if let Some(notice) = &app.mod_notice {
            truncated_label(ui, notice, theme::FONT_CAPTION, p.accent_blue, false);
        }
    });

    ui.add_space(6.0);

    // 2. CurseForge Key 配置 / 权限受限提示（仅缺失或受限时显示）
    if app.mod_platform == ModPlatform::CurseForge {
        let effective_key = app.effective_cf_api_key();
        if effective_key.is_empty() {
            compact_card(ui, |ui| {
                ui.set_width(ui.available_width());
                row_right_first_with(
                    ui,
                    app,
                    |ui, app| {
                        let ctx = ui.ctx().clone();
                        if secondary_button(ui, true, i18n::tr("去设置页", "Settings")).clicked() {
                            app.switch_page(&ctx, Page::Settings);
                        }
                        if primary_button(
                            ui,
                            !app.cf_key_testing && !app.cf_key_input.trim().is_empty(),
                            if app.cf_key_testing {
                                i18n::tr("测试中...", "Testing...")
                            } else {
                                i18n::tr("保存并测试 Key", "Save & Test")
                            },
                            egui::vec2(116.0, 28.0),
                        )
                        .clicked()
                        {
                            app.trigger_test_cf_key();
                        }
                    },
                    |ui, app| {
                        ui.label(
                            RichText::new("CurseForge Key:")
                                .size(theme::FONT_BODY)
                                .strong()
                                .color(p.warning),
                        );
                        ui.add(
                            egui::TextEdit::singleline(&mut app.cf_key_input)
                                .password(true)
                                .hint_text(i18n::tr(
                                    "粘贴 CurseForge API Key；或切换上方 Modrinth 免 Key 搜索",
                                    "Paste CurseForge API Key, or use Modrinth without a key",
                                ))
                                .desired_width(ui.available_width()),
                        );
                    },
                );
            });
            ui.add_space(6.0);
        } else if app.cf_search_restricted {
            compact_card(ui, |ui| {
                ui.set_width(ui.available_width());
                row_right_first(
                    ui,
                    |ui| {
                        pill_badge(
                            ui,
                            i18n::tr("CurseForge 搜索受限", "CurseForge Search Limited"),
                            p.warning,
                            theme::mix_color(p.surface, p.warning, 0.2),
                        );
                    },
                    |ui| {
                        truncated_label(
                            ui,
                            i18n::tr(
                                "API Key 有效但服务端禁止访问 /v1/mods/search：可输入数字 ID 直查、留空看热门，或切换 Modrinth。",
                                "Key is valid but /v1/mods/search is restricted. Use a numeric ID, blank for featured, or switch to Modrinth.",
                            ),
                            theme::FONT_CAPTION,
                            p.warning,
                            false,
                        );
                    },
                );
            });
            ui.add_space(6.0);
        }
    }

    // 3. 搜索结果与可下载文件精确双栏（50/50 分配，左侧紧凑高密度显示 10+ 条）
    two_column_split_with(
        ui,
        app,
        0.50,
        10.0,
        |ui, app| render_results_left_column(app, ui),
        |ui, app| render_files_right_column(app, ui),
    );
}

fn render_results_left_column(app: &mut LauncherApp, ui: &mut egui::Ui) {
    let p = theme::current();

    // 预先提取图标与译文，避免在滚动循环中与 &app.mod_results 发生可变借用冲突
    let prep: Vec<(Option<String>, String, bool)> = app
        .mod_results
        .iter()
        .map(|item| {
            let (sum, is_zh) = app.get_display_summary(item);
            (item.icon_url.clone(), sum, is_zh)
        })
        .collect();
    let item_meta: Vec<(Option<egui::TextureId>, String, bool)> = prep
        .into_iter()
        .map(|(url, sum, is_zh)| {
            let tex = url.as_deref().and_then(|u| app.get_or_request_icon(u));
            (tex, sum, is_zh)
        })
        .collect();

    let page_size = app.mod_page_size.max(1);
    let total_hits = app.mod_total_hits.max(app.mod_results.len());
    let total_pages = calc_total_pages(total_hits, page_size);
    let cur_page = app.mod_page.min(total_pages.saturating_sub(1));

    compact_card(ui, |ui| {
        ui.set_width(ui.available_width());
        let header_txt = if app.mod_results.is_empty() {
            format!("{} ({})", i18n::tr("搜索结果", "Results"), app.mod_results.len())
        } else {
            format!(
                "{} ({}/{} · {} {})",
                i18n::tr("搜索结果", "Results"),
                cur_page + 1,
                total_pages,
                total_hits,
                i18n::tr("项", "items")
            )
        };
        row_right_first(
            ui,
            |ui| {
                if !app.mod_results.is_empty() {
                    ui.label(
                        RichText::new(i18n::tr("点击条目查看可下载文件", "Click an item for files"))
                            .size(theme::FONT_CAPTION)
                            .color(p.text_muted),
                    );
                }
            },
            |ui| {
                truncated_label(ui, &header_txt, theme::FONT_SECTION, p.text_primary, true);
            },
        );
        ui.add_space(4.0);

        if app.mod_searching {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(
                    RichText::new(i18n::tr("正在请求平台数据...", "Fetching results..."))
                        .size(theme::FONT_BODY),
                );
            });
            return;
        }

        if app.mod_results.is_empty() {
            ui.add(
                egui::Label::new(
                    RichText::new(i18n::tr(
                        "输入关键词（或留空搜索热门）开始浏览。",
                        "Enter a keyword (or leave blank for popular items) to search.",
                    ))
                    .size(theme::FONT_BODY)
                    .color(p.text_muted),
                )
                .wrap(),
            );
            return;
        }

        let mut clicked_mod: Option<ModSearchResult> = None;
        let show_pager = total_pages > 1 || cur_page > 0;
        let pager_reserve = if show_pager { 34.0 } else { 4.0 };
        let scroll_h = (ui.available_height() - pager_reserve).max(180.0);

        egui::ScrollArea::vertical()
            .id_salt(("mod_search_scroll", cur_page))
            .max_height(scroll_h)
            .show(ui, |ui| {
                for (idx, item) in app.mod_results.iter().enumerate() {
                    let is_selected = app
                        .selected_mod
                        .as_ref()
                        .is_some_and(|m| m.id == item.id && m.platform == item.platform);
                    let (tex_id, summary_txt, is_zh) = &item_meta[idx];

                    let frame_resp = egui::Frame::none()
                        .fill(if is_selected {
                            p.accent_soft
                        } else {
                            p.surface_elevated
                        })
                        .stroke(Stroke::new(
                            1.0_f32,
                            if is_selected { p.border_active } else { p.border },
                        ))
                        .rounding(Rounding::same(9.0))
                        .inner_margin(egui::Margin::symmetric(9.0, 5.0))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.spacing_mut().item_spacing.y = 1.0;

                            ui.horizontal(|ui| {
                                draw_content_icon(ui, *tex_id, &item.name, 34.0, 7.0);
                                ui.add_space(4.0);
                                ui.vertical(|ui| {
                                    ui.set_width(ui.available_width());
                                    let author_short = if item.author.chars().count() > 12 {
                                        format!(
                                            "{}…",
                                            item.author.chars().take(11).collect::<String>()
                                        )
                                    } else {
                                        item.author.clone()
                                    };
                                    row_right_first(
                                        ui,
                                        |ui| {
                                            pill_badge(
                                                ui,
                                                &format!("⬇ {}", format_downloads(item.downloads)),
                                                p.accent,
                                                p.accent_soft,
                                            );
                                            ui.label(
                                                RichText::new(author_short)
                                                    .size(theme::FONT_CAPTION)
                                                    .color(p.text_muted),
                                            );
                                        },
                                        |ui| {
                                            truncated_label(
                                                ui,
                                                &item.name,
                                                theme::FONT_BODY,
                                                p.text_primary,
                                                true,
                                            );
                                        },
                                    );

                                    let sum_disp = if summary_txt.trim().is_empty() {
                                        i18n::tr("暂无简介", "No description")
                                    } else {
                                        summary_txt.as_str()
                                    };
                                    let hover_txt = if *is_zh && !item.summary.is_empty() {
                                        format!(
                                            "{sum_disp}\n\n{}: {}",
                                            i18n::tr("原文", "Original"),
                                            item.summary
                                        )
                                    } else {
                                        sum_disp.to_string()
                                    };
                                    let sum_r = ui.add(
                                        egui::Label::new(
                                            RichText::new(sum_disp)
                                                .size(theme::FONT_CAPTION)
                                                .color(p.text_secondary),
                                        )
                                        .truncate(),
                                    );
                                    if !hover_txt.is_empty() {
                                        sum_r.on_hover_text(hover_txt);
                                    }
                                });
                            });
                        });

                    let row_id = ui.make_persistent_id(("mod_res_row", cur_page, idx));
                    let click_resp = ui
                        .interact(frame_resp.response.rect, row_id, egui::Sense::click())
                        .on_hover_cursor(egui::CursorIcon::PointingHand);
                    if click_resp.hovered() && !is_selected {
                        ui.painter().rect_stroke(
                            frame_resp.response.rect,
                            Rounding::same(9.0),
                            Stroke::new(1.0_f32, p.accent.gamma_multiply(0.6)),
                        );
                    }
                    if click_resp.clicked() {
                        clicked_mod = Some(item.clone());
                    }

                    ui.add_space(3.0);
                }
            });

        if show_pager {
            ui.add_space(4.0);
            let mut next_page: Option<usize> = None;
            row_right_first(
                ui,
                |ui| {
                    ui.label(
                        RichText::new(format!("{total_pages} {}", i18n::tr("页", "pages")))
                            .size(theme::FONT_CAPTION)
                            .color(p.text_muted),
                    );
                },
                |ui| {
                    ui.horizontal(|ui| {
                        if compact_btn(
                            ui,
                            cur_page > 0 && !app.mod_searching,
                            false,
                            i18n::tr("首页", "First"),
                            egui::vec2(44.0, 24.0),
                            7.0,
                        )
                        .clicked()
                        {
                            next_page = Some(0);
                        }
                        if compact_btn(
                            ui,
                            cur_page > 0 && !app.mod_searching,
                            false,
                            i18n::tr("上一页", "Prev"),
                            egui::vec2(54.0, 24.0),
                            7.0,
                        )
                        .clicked()
                        {
                            next_page = Some(cur_page - 1);
                        }

                        // 最多展示 5 个邻近页码按钮
                        let start_p = cur_page.saturating_sub(2);
                        let end_p = (start_p + 5).min(total_pages);
                        let start_p = end_p.saturating_sub(5);
                        for p_idx in start_p..end_p {
                            let is_cur = p_idx == cur_page;
                            if compact_btn(
                                ui,
                                !is_cur && !app.mod_searching,
                                is_cur,
                                &(p_idx + 1).to_string(),
                                egui::vec2(26.0, 24.0),
                                7.0,
                            )
                            .clicked()
                            {
                                next_page = Some(p_idx);
                            }
                        }

                        if compact_btn(
                            ui,
                            cur_page + 1 < total_pages && !app.mod_searching,
                            false,
                            i18n::tr("下一页", "Next"),
                            egui::vec2(54.0, 24.0),
                            7.0,
                        )
                        .clicked()
                        {
                            next_page = Some(cur_page + 1);
                        }
                    });
                },
            );

            if let Some(target_p) = next_page {
                app.trigger_search_mods_page(target_p);
            }
        }

        if let Some(m) = clicked_mod {
            let pid = m.id.clone();
            let plat = m.platform;
            app.selected_mod = Some(m);
            app.trigger_fetch_mod_versions(plat, pid);
        }
    });
}

fn render_files_right_column(app: &mut LauncherApp, ui: &mut egui::Ui) {
    let p = theme::current();
    let selected_meta = app.selected_mod.as_ref().map(|m| {
        let (sum, is_zh) = app.get_display_summary(m);
        (m.icon_url.clone(), sum, is_zh)
    });
    let selected_tex = selected_meta
        .as_ref()
        .and_then(|(u, _, _)| u.as_deref())
        .and_then(|u| app.get_or_request_icon(u));

    compact_card(ui, |ui| {
        ui.set_width(ui.available_width());
        let target_label = if app.content_kind == ContentKind::Modpack {
            i18n::tr("自动新建实例", "New Instance").to_string()
        } else {
            app.current_mod_target_label()
        };
        truncated_label(
            ui,
            &format!(
                "{} ({}: {target_label})",
                i18n::tr("可下载文件", "Files"),
                i18n::tr("目标", "Target")
            ),
            theme::FONT_SECTION,
            p.text_primary,
            true,
        );
        ui.add_space(6.0);

        if let Some(m) = &app.selected_mod {
            ui.horizontal_top(|ui| {
                draw_content_icon(ui, selected_tex, &m.name, 46.0, 9.0);
                ui.add_space(4.0);
                ui.vertical(|ui| {
                    ui.set_width(ui.available_width());
                    row_right_first(
                        ui,
                        |ui| {
                            pill_badge(
                                ui,
                                &format!("⬇ {}", format_downloads(m.downloads)),
                                p.accent,
                                p.accent_soft,
                            );
                        },
                        |ui| {
                            truncated_label(ui, &m.name, theme::FONT_SECTION, p.accent, true);
                        },
                    );
                    truncated_label(
                        ui,
                        &format!(
                            "{}: {} · ID: {} · {}",
                            i18n::tr("作者", "By"),
                            m.author,
                            m.id,
                            m.website_url
                        ),
                        theme::FONT_CAPTION,
                        p.text_muted,
                        false,
                    );
                });
            });

            if let Some((_, sum, is_zh)) = &selected_meta {
                if !sum.trim().is_empty() {
                    ui.add_space(4.0);
                    let desc_r = ui.add(
                        egui::Label::new(
                            RichText::new(sum)
                                .size(theme::FONT_BODY)
                                .color(p.text_secondary),
                        )
                        .wrap(),
                    );
                    if *is_zh && !m.summary.is_empty() {
                        desc_r.on_hover_text(format!(
                            "{}: {}",
                            i18n::tr("原文", "Original"),
                            m.summary
                        ));
                    }
                }
            }
            ui.add_space(4.0);
            ui.separator();
            ui.add_space(4.0);
        } else {
            ui.label(
                RichText::new(i18n::tr(
                    "请在左侧点击任意项目查看完整简介与适配文件。",
                    "Select an item on the left to view description and compatible files.",
                ))
                .size(theme::FONT_BODY)
                .color(p.text_muted),
            );
            return;
        }

        if app.mod_versions_loading {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(
                    RichText::new(i18n::tr("正在加载版本文件...", "Loading files..."))
                        .size(theme::FONT_BODY),
                );
            });
            return;
        }

        if app.selected_mod_versions.is_empty() {
            ui.add(
                egui::Label::new(
                    RichText::new(i18n::tr(
                        "未找到匹配当前筛选条件的文件，可尝试清空 MC 版本或加载器过滤。",
                        "No matching files found. Try clearing MC version or loader filters.",
                    ))
                    .size(theme::FONT_BODY)
                    .color(p.warning),
                )
                .wrap(),
            );
            return;
        }

        let mut to_download = None;
        let scroll_h = (ui.available_height() - 8.0).max(160.0);
        egui::ScrollArea::vertical()
            .id_salt("mod_versions_scroll")
            .max_height(scroll_h)
            .show(ui, |ui| {
                for v in &app.selected_mod_versions {
                    sub_card_frame(ui, false, |ui| {
                        ui.set_width(ui.available_width());
                        truncated_label(
                            ui,
                            &v.file_name,
                            theme::FONT_BODY,
                            p.text_primary,
                            true,
                        );
                        let gv = if v.game_versions.is_empty() {
                            "-".to_string()
                        } else {
                            v.game_versions
                                .iter()
                                .take(4)
                                .cloned()
                                .collect::<Vec<_>>()
                                .join(", ")
                        };
                        let ld = if v.loaders.is_empty() {
                            String::new()
                        } else {
                            format!(" | {}", v.loaders.join(", "))
                        };
                        let size_str = v
                            .size
                            .map(format_bytes)
                            .unwrap_or_else(|| i18n::tr("未知大小", "Unknown size").to_string());
                        let dep_count = v
                            .dependencies
                            .iter()
                            .filter(|d| d.dependency_type == ModDependencyType::Required)
                            .count();

                        row_right_first(
                            ui,
                            |ui| {
                                if dep_count > 0 && app.content_kind == ContentKind::Mod {
                                    pill_badge(
                                        ui,
                                        &format!("{dep_count} {}", i18n::tr("前置", "deps")),
                                        p.accent_blue,
                                        theme::mix_color(p.surface, p.accent_blue, 0.16),
                                    );
                                }
                            },
                            |ui| {
                                truncated_label(
                                    ui,
                                    &format!(
                                        "{}: {gv}{ld} · {size_str}",
                                        i18n::tr("适用", "For")
                                    ),
                                    theme::FONT_CAPTION,
                                    p.text_secondary,
                                    false,
                                );
                            },
                        );

                        ui.add_space(4.0);
                        if v.download_url.is_none() {
                            ui.label(
                                RichText::new(i18n::tr(
                                    "作者禁止第三方客户端直接下载，请前往官网手动获取。",
                                    "Third-party download disabled by author. Please download from website.",
                                ))
                                .size(theme::FONT_CAPTION)
                                .color(p.warning),
                            );
                        } else {
                            let dl_lbl = match app.content_kind {
                                ContentKind::Shader => {
                                    i18n::tr("下载到 shaderpacks/", "Download to shaderpacks/")
                                }
                                ContentKind::ResourcePack => {
                                    i18n::tr("下载到 resourcepacks/", "Download to resourcepacks/")
                                }
                                ContentKind::Modpack => {
                                    i18n::tr("下载并自动导入整合包", "Download & Import Pack")
                                }
                                ContentKind::World => {
                                    i18n::tr("下载并解压导入 saves/", "Download to saves/")
                                }
                                ContentKind::Schematic => {
                                    i18n::tr("下载到 schematics/", "Download to schematics/")
                                }
                                ContentKind::Mod => {
                                    i18n::tr("下载到 mods（含前置）", "Download to mods/ (+deps)")
                                }
                            };
                            if primary_button(ui, true, dl_lbl, egui::vec2(220.0, 30.0)).clicked()
                            {
                                to_download = Some(v.clone());
                            }
                        }
                    });
                    ui.add_space(6.0);
                }
            });

        if let Some(ver) = to_download {
            app.trigger_download_mod(ver);
        }
    });
}

/// 在线投影原理图浏览器（接入 MineMev 公开 API + 直链下载 + 一键装 Litematica）
fn render_schematics_browser(app: &mut LauncherApp, ui: &mut egui::Ui) {
    let p = theme::current();

    compact_card(ui, |ui| {
        ui.set_width(ui.available_width());
        let mut do_search = false;
        ui.horizontal_wrapped(|ui| {
            ui.label(
                RichText::new(i18n::tr("搜索：", "Search:"))
                    .size(theme::FONT_BODY)
                    .color(p.text_secondary),
            );
            let resp = search_text_edit(
                ui,
                &mut app.mod_query,
                i18n::tr("如 iron / raid / storage", "e.g. iron / raid / storage"),
                (ui.available_width() * 0.22).clamp(130.0, 210.0),
            );
            if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                do_search = true;
            }

            ui.label(
                RichText::new("MC:")
                    .size(theme::FONT_BODY)
                    .color(p.text_secondary),
            );
            ui.add(
                egui::TextEdit::singleline(&mut app.mod_mc_filter)
                    .hint_text(i18n::tr("1.21.1 / 留空", "1.21.1 / Any"))
                    .desired_width(86.0),
            );

            ui.label(
                RichText::new(i18n::tr("分类：", "Tag:"))
                    .size(theme::FONT_BODY)
                    .color(p.text_secondary),
            );
            let cur_tag_label = app
                .mod_category_filter
                .as_deref()
                .and_then(|id| {
                    SCHEMATIC_CATEGORIES
                        .iter()
                        .find(|(k, _, _)| *k == id)
                        .map(|(_, zh, en)| i18n::tr(zh, en))
                })
                .unwrap_or_else(|| i18n::tr("全部", "All"));
            egui::ComboBox::from_id_salt("schematic_tag_combo")
                .width(104.0)
                .selected_text(cur_tag_label)
                .show_ui(ui, |ui| {
                    if ui
                        .selectable_label(app.mod_category_filter.is_none(), i18n::tr("全部", "All"))
                        .clicked()
                    {
                        app.mod_category_filter = None;
                        do_search = true;
                    }
                    for &(id, zh, en) in SCHEMATIC_CATEGORIES {
                        let sel = app.mod_category_filter.as_deref() == Some(id);
                        if ui.selectable_label(sel, i18n::tr(zh, en)).clicked() {
                            app.mod_category_filter = Some(id.to_string());
                            do_search = true;
                        }
                    }
                });

            if primary_button(
                ui,
                !app.schematic_searching,
                if app.schematic_searching {
                    i18n::tr("搜索中...", "Searching...")
                } else {
                    i18n::tr("搜索投影", "Search")
                },
                egui::vec2(86.0, 26.0),
            )
            .clicked()
            {
                do_search = true;
            }
            if app.schematic_searching {
                ui.spinner();
            }
        });

        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            ui.label(
                RichText::new(i18n::tr("安装目标：", "Target:"))
                    .size(theme::FONT_CAPTION)
                    .strong()
                    .color(p.text_primary),
            );
            let cur_target = app
                .mod_target_version
                .clone()
                .unwrap_or_else(|| i18n::tr("全局 schematics/", "Global schematics/").to_string());
            egui::ComboBox::from_id_salt("schem_target_ver_combo")
                .width(190.0)
                .selected_text(cur_target)
                .show_ui(ui, |ui| {
                    for ver in &app.installed_versions {
                        let sel = app.mod_target_version.as_deref() == Some(ver.id.as_str());
                        if ui.selectable_label(sel, &ver.id).clicked() {
                            app.mod_target_version = Some(ver.id.clone());
                        }
                    }
                    if ui
                        .selectable_label(
                            app.mod_target_version.is_none(),
                            i18n::tr("全局 schematics/", "Global schematics/"),
                        )
                        .clicked()
                    {
                        app.mod_target_version = None;
                    }
                });

            if secondary_button(
                ui,
                true,
                i18n::tr("一键装 Litematica/Forgematica", "Install Litematica"),
            )
            .clicked()
            {
                app.trigger_install_litematica_mods();
            }
            if secondary_button(ui, true, i18n::tr("导入本地投影", "Import File")).clicked() {
                app.trigger_pick_schematic_file();
            }
            ui.add(
                egui::TextEdit::singleline(&mut app.content_url_input)
                    .hint_text(i18n::tr("或粘贴 .litematic/.schem 直链", "Or paste direct URL"))
                    .desired_width(180.0),
            );
            if secondary_button(
                ui,
                !app.content_url_input.trim().is_empty(),
                i18n::tr("直链下载", "Download URL"),
            )
            .clicked()
            {
                app.trigger_download_schematic_url();
            }
        });

        if do_search {
            app.trigger_search_schematics_page(0);
        }
    });
    ui.add_space(6.0);

    two_column_split_with(
        ui,
        app,
        0.52,
        10.0,
        |ui, app| {
            compact_card(ui, |ui| {
                ui.set_width(ui.available_width());
                row_right_first(
                    ui,
                    |ui| {
                        ui.label(
                            RichText::new(format!(
                                "{} / {} {}",
                                app.schematic_page + 1,
                                app.schematic_total_pages.max(1),
                                i18n::tr("页", "pages")
                            ))
                            .size(theme::FONT_CAPTION)
                            .color(p.text_muted),
                        );
                    },
                    |ui| {
                        ui.label(
                            RichText::new(format!(
                                "{} ({})",
                                i18n::tr("投影列表", "Schematics"),
                                app.schematic_total_items
                            ))
                            .size(theme::FONT_SECTION)
                            .strong()
                            .color(p.text_primary),
                        );
                    },
                );
                ui.add_space(4.0);

                let list_h = (ui.available_height() - 40.0).max(180.0);
                let mut picked = None;
                let items = app.schematic_results.clone();
                let thumbs: Vec<Option<egui::TextureId>> = items
                    .iter()
                    .map(|it| {
                        it.thumbnail_url
                            .as_deref()
                            .and_then(|u| app.get_or_request_icon(u))
                    })
                    .collect();

                egui::ScrollArea::vertical()
                    .id_salt("schematics_search_scroll")
                    .max_height(list_h)
                    .show(ui, |ui| {
                        if items.is_empty() && !app.schematic_searching {
                            ui.label(
                                RichText::new(i18n::tr(
                                    "暂无结果，可点击「搜索投影」加载 MineMev 热门建筑与机器。",
                                    "No results yet. Click Search to browse MineMev schematics.",
                                ))
                                .size(theme::FONT_CAPTION)
                                .color(p.text_muted),
                            );
                        }
                        for (idx, it) in items.iter().enumerate() {
                            let is_sel = app
                                .selected_schematic
                                .as_ref()
                                .is_some_and(|s| s.uuid == it.uuid);
                            let resp = egui::Frame::none()
                                .fill(if is_sel { p.accent_soft } else { p.surface_elevated })
                                .stroke(Stroke::new(
                                    1.0_f32,
                                    if is_sel { p.border_active } else { p.border },
                                ))
                                .rounding(Rounding::same(8.0))
                                .inner_margin(egui::Margin::symmetric(8.0, 6.0))
                                .show(ui, |ui| {
                                    ui.set_width(ui.available_width());
                                    ui.horizontal(|ui| {
                                        draw_content_icon(ui, thumbs[idx], &it.name, 36.0, 6.0);
                                        ui.vertical(|ui| {
                                            row_right_first(
                                                ui,
                                                |ui| {
                                                    ui.label(
                                                        RichText::new(format_downloads(it.downloads))
                                                            .size(theme::FONT_BADGE)
                                                            .color(p.text_muted),
                                                    );
                                                },
                                                |ui| {
                                                    truncated_label(
                                                        ui,
                                                        &it.name,
                                                        theme::FONT_BODY,
                                                        p.text_primary,
                                                        true,
                                                    );
                                                },
                                            );
                                            let tags = if i18n::is_en() {
                                                &it.tags_en
                                            } else {
                                                &it.tags_zh
                                            };
                                            let meta = format!(
                                                "{} · {} · {}",
                                                it.author,
                                                it.versions.iter().take(2).cloned().collect::<Vec<_>>().join("/"),
                                                tags.iter().take(2).cloned().collect::<Vec<_>>().join(", ")
                                            );
                                            truncated_label(
                                                ui,
                                                &meta,
                                                theme::FONT_BADGE,
                                                p.text_secondary,
                                                false,
                                            );
                                        });
                                    });
                                })
                                .response
                                .interact(egui::Sense::click());
                            if resp.clicked() {
                                picked = Some(it.clone());
                            }
                            ui.add_space(4.0);
                        }
                    });

                if let Some(it) = picked {
                    app.trigger_fetch_schematic_files(it);
                }

                ui.add_space(4.0);
                let cur_p = app.schematic_page;
                let max_p = app.schematic_total_pages.max(1);
                ui.horizontal(|ui| {
                    if compact_btn(
                        ui,
                        cur_p > 0 && !app.schematic_searching,
                        false,
                        i18n::tr("上一页", "Prev"),
                        egui::vec2(64.0, 24.0),
                        6.0,
                    )
                    .clicked()
                    {
                        app.trigger_search_schematics_page(cur_p.saturating_sub(1));
                    }
                    if compact_btn(
                        ui,
                        cur_p + 1 < max_p && !app.schematic_searching,
                        false,
                        i18n::tr("下一页", "Next"),
                        egui::vec2(64.0, 24.0),
                        6.0,
                    )
                    .clicked()
                    {
                        app.trigger_search_schematics_page(cur_p + 1);
                    }
                });
            });
        },
        |ui, app| {
            compact_card(ui, |ui| {
                ui.set_width(ui.available_width());
                let Some(sel) = app.selected_schematic.clone() else {
                    ui.label(
                        RichText::new(i18n::tr(
                            "请在左侧点击任意投影查看详情与下载文件。",
                            "Select a schematic on the left to view details and download files.",
                        ))
                        .size(theme::FONT_BODY)
                        .color(p.text_muted),
                    );
                    return;
                };

                let thumb = sel
                    .thumbnail_url
                    .as_deref()
                    .and_then(|u| app.get_or_request_icon(u));
                ui.horizontal(|ui| {
                    draw_content_icon(ui, thumb, &sel.name, 48.0, 8.0);
                    ui.vertical(|ui| {
                        truncated_label(
                            ui,
                            &sel.name,
                            theme::FONT_SECTION,
                            p.text_primary,
                            true,
                        );
                        ui.label(
                            RichText::new(format!("{} · {}", sel.author, format_downloads(sel.downloads)))
                                .size(theme::FONT_CAPTION)
                                .color(p.text_secondary),
                        );
                    });
                });
                ui.add_space(6.0);
                if ui
                    .small_button(i18n::tr("在浏览器打开原页", "Open in Browser"))
                    .clicked()
                {
                    app.open_url(&sel.web_url);
                }
                ui.add_space(4.0);
                let tags = if i18n::is_en() {
                    &sel.tags_en
                } else {
                    &sel.tags_zh
                };
                if !tags.is_empty() {
                    ui.horizontal_wrapped(|ui| {
                        for t in tags.iter().take(6) {
                            pill_badge(ui, t, p.accent, p.accent_soft);
                        }
                    });
                }
                ui.add_space(6.0);
                if !sel.description.is_empty() {
                    ui.add(
                        egui::Label::new(
                            RichText::new(&sel.description)
                                .size(theme::FONT_CAPTION)
                                .color(p.text_secondary),
                        )
                        .wrap(),
                    );
                }
                ui.add_space(8.0);
                ui.separator();
                ui.add_space(4.0);
                ui.label(
                    RichText::new(i18n::tr("可下载投影文件：", "Downloadable Files:"))
                        .size(theme::FONT_BODY)
                        .strong()
                        .color(p.text_primary),
                );
                if app.schematic_files_loading {
                    ui.spinner();
                    return;
                }
                let mut dl_file = None;
                let files_h = (ui.available_height() - 12.0).max(120.0);
                egui::ScrollArea::vertical()
                    .id_salt("schematics_files_scroll")
                    .max_height(files_h)
                    .show(ui, |ui| {
                        for f in &app.selected_schematic_files {
                            sub_card_frame(ui, false, |ui| {
                                ui.set_width(ui.available_width());
                                row_right_first(
                                    ui,
                                    |ui| {
                                        if f.is_verified {
                                            pill_badge(
                                                ui,
                                                i18n::tr("已验证", "Verified"),
                                                p.success,
                                                p.accent_soft,
                                            );
                                        }
                                        pill_badge(ui, &f.file_type, p.accent, p.accent_soft);
                                    },
                                    |ui| {
                                        truncated_label(
                                            ui,
                                            &f.file_name,
                                            theme::FONT_CAPTION,
                                            p.text_primary,
                                            true,
                                        );
                                    },
                                );
                                ui.horizontal_wrapped(|ui| {
                                    if let Some(sz) = f.file_size {
                                        ui.label(
                                            RichText::new(format_bytes(sz))
                                                .size(theme::FONT_BADGE)
                                                .color(p.text_muted),
                                        );
                                    }
                                    if !f.versions.is_empty() {
                                        ui.label(
                                            RichText::new(f.versions.join(", "))
                                                .size(theme::FONT_BADGE)
                                                .color(p.text_secondary),
                                        );
                                    }
                                });
                                if primary_button(
                                    ui,
                                    true,
                                    i18n::tr("下载到 schematics/", "Download to schematics/"),
                                    egui::vec2(176.0, 26.0),
                                )
                                .clicked()
                                {
                                    dl_file = Some(f.clone());
                                }
                            });
                            ui.add_space(4.0);
                        }
                    });
                if let Some(f) = dl_file {
                    app.trigger_download_schematic(f);
                }
            });
        },
    );
}
