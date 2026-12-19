use egui::{RichText, Rounding, Stroke};

use crate::app::LauncherApp;
use crate::core::neoforge::mc_to_neoforge_prefix;
use crate::model::loader::LoaderKind;
use crate::ui::{
    card_frame, i18n, loader_badge, page_header_with_actions, primary_button, row_right_first,
    search_text_edit, secondary_button, theme, truncated_label, two_column_split_with,
};

/// Minecraft 游戏与加载器下载安装页面（支持 Fabric API 自动安装与多任务并行下载）
pub fn render_download_mc(app: &mut LauncherApp, ui: &mut egui::Ui) {
    let p = theme::current();

    page_header_with_actions(
        ui,
        i18n::tr("下载 Minecraft", "Download Minecraft"),
        i18n::tr(
            "支持原版、Fabric（含可选 Fabric API）、Forge 与 NeoForge 一键安装与自动依赖校验",
            "Install Vanilla, Fabric (optional Fabric API), Forge, and NeoForge with auto dependency verification",
        ),
        |ui| {
            if secondary_button(
                ui,
                !app.manifest_loading,
                i18n::tr("刷新版本清单", "Refresh Versions"),
            )
            .clicked()
            {
                app.trigger_fetch_manifest();
            }
        },
    );

    card_frame(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal_wrapped(|ui| {
            ui.label(
                RichText::new(i18n::tr("搜索版本：", "Search:"))
                    .size(theme::FONT_BODY)
                    .color(p.text_secondary),
            );
            let w = (ui.available_width() * 0.28).clamp(150.0, 240.0);
            search_text_edit(
                ui,
                &mut app.mc_search,
                i18n::tr("例如 1.21.1 或 1.20.1", "e.g. 1.21.1 or 1.20.1"),
                w,
            );
            ui.checkbox(&mut app.show_snapshots, i18n::tr("显示快照版", "Snapshots"));
            ui.checkbox(&mut app.show_old, i18n::tr("显示远古版", "Old Beta/Alpha"));
        });
    });
    ui.add_space(10.0);

    two_column_split_with(
        ui,
        app,
        0.42,
        12.0,
        |ui, app| render_mc_list_left(app, ui),
        |ui, app| render_mc_config_right(app, ui),
    );
}

fn render_mc_list_left(app: &mut LauncherApp, ui: &mut egui::Ui) {
    let p = theme::current();
    card_frame(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(
            RichText::new(i18n::tr("选择 Minecraft 版本", "Select Minecraft Version"))
                .size(theme::FONT_SECTION)
                .strong()
                .color(p.text_primary),
        );
        ui.add_space(6.0);

        if app.manifest_loading {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(
                    RichText::new(i18n::tr("正在拉取版本清单...", "Loading version manifest..."))
                        .size(theme::FONT_BODY),
                );
            });
            return;
        }
        if app.manifest.is_empty() {
            ui.label(
                RichText::new(i18n::tr(
                    "暂无版本清单数据，请点击右上角刷新。",
                    "No version data yet. Click Refresh above.",
                ))
                .size(theme::FONT_BODY)
                .color(p.text_muted),
            );
            return;
        }

        let search_lower = app.mc_search.trim().to_lowercase();
        let filtered: Vec<_> = app
            .manifest
            .iter()
            .filter(|v| {
                let type_ok = match v.version_type.as_str() {
                    "release" => true,
                    "snapshot" => app.show_snapshots,
                    _ => app.show_old,
                };
                let search_ok =
                    search_lower.is_empty() || v.id.to_lowercase().contains(&search_lower);
                type_ok && search_ok
            })
            .take(150)
            .collect();

        let mut clicked_mc = None;
        let scroll_h = (ui.available_height() - 8.0).max(160.0);
        egui::ScrollArea::vertical()
            .id_salt("mc_manifest_scroll")
            .max_height(scroll_h)
            .show(ui, |ui| {
                for (idx, v) in filtered.into_iter().enumerate() {
                    let is_selected =
                        app.selected_mc_for_install.as_deref() == Some(v.id.as_str());
                    let type_tag = match v.version_type.as_str() {
                        "release" => i18n::tr("正式版", "Release"),
                        "snapshot" => i18n::tr("快照版", "Snapshot"),
                        _ => i18n::tr("远古版", "Old"),
                    };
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
                        .rounding(Rounding::same(10.0))
                        .inner_margin(egui::Margin::symmetric(12.0, 8.0))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            row_right_first(
                                ui,
                                |ui| {
                                    ui.label(
                                        RichText::new(type_tag)
                                            .size(theme::FONT_CAPTION)
                                            .color(p.text_muted),
                                    );
                                },
                                |ui| {
                                    truncated_label(
                                        ui,
                                        &v.id,
                                        theme::FONT_BODY,
                                        if is_selected {
                                            p.accent
                                        } else {
                                            p.text_primary
                                        },
                                        true,
                                    );
                                },
                            );
                        });
                    let row_id = ui.make_persistent_id(("mc_ver_row", idx, &v.id));
                    let click_resp = ui
                        .interact(frame_resp.response.rect, row_id, egui::Sense::click())
                        .on_hover_cursor(egui::CursorIcon::PointingHand);
                    if click_resp.hovered() && !is_selected {
                        ui.painter().rect_stroke(
                            frame_resp.response.rect,
                            Rounding::same(10.0),
                            Stroke::new(1.0_f32, p.accent.gamma_multiply(0.6)),
                        );
                    }
                    if click_resp.clicked() {
                        clicked_mc = Some(v.id.clone());
                    }
                    ui.add_space(4.0);
                }
            });

        if let Some(mc) = clicked_mc {
            app.selected_mc_for_install = Some(mc.clone());
            if app.selected_loader != LoaderKind::Vanilla {
                app.trigger_fetch_loaders(mc, app.selected_loader);
            }
        }
    });
}

fn render_mc_config_right(app: &mut LauncherApp, ui: &mut egui::Ui) {
    let p = theme::current();
    card_frame(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(
            RichText::new(i18n::tr("安装配置", "Install Options"))
                .size(theme::FONT_SECTION)
                .strong()
                .color(p.text_primary),
        );
        ui.add_space(8.0);

        let Some(mc_ver) = app.selected_mc_for_install.clone() else {
            ui.label(
                RichText::new(i18n::tr(
                    "请先在左侧列表选择一个 Minecraft 版本。",
                    "Select a Minecraft version from the list on the left.",
                ))
                .size(theme::FONT_BODY)
                .color(p.text_muted),
            );
            return;
        };

        row_right_first(
            ui,
            |ui| {
                loader_badge(ui, app.selected_loader);
            },
            |ui| {
                truncated_label(
                    ui,
                    &format!("{}: {mc_ver}", i18n::tr("已选 Minecraft", "Selected MC")),
                    theme::FONT_SECTION,
                    p.accent,
                    true,
                );
            },
        );
        ui.add_space(8.0);

        ui.label(
            RichText::new(i18n::tr("选择模组加载器：", "Mod Loader:"))
                .size(theme::FONT_BODY)
                .color(p.text_secondary),
        );
        let mut loader_changed = false;
        ui.horizontal_wrapped(|ui| {
            for ld in [
                LoaderKind::Vanilla,
                LoaderKind::Fabric,
                LoaderKind::Forge,
                LoaderKind::NeoForge,
            ] {
                if ui
                    .selectable_label(
                        app.selected_loader == ld,
                        RichText::new(ld.display_name()).size(theme::FONT_BODY),
                    )
                    .clicked()
                    && app.selected_loader != ld
                {
                    app.selected_loader = ld;
                    loader_changed = true;
                }
            }
        });

        if loader_changed && app.selected_loader != LoaderKind::Vanilla {
            app.trigger_fetch_loaders(mc_ver.clone(), app.selected_loader);
        }

        ui.add_space(8.0);
        ui.separator();
        ui.add_space(8.0);

        let combo_w = ui.available_width().clamp(180.0, 280.0);
        match app.selected_loader {
            LoaderKind::Vanilla => {
                ui.add(
                    egui::Label::new(
                        RichText::new(i18n::tr(
                            "将下载并校验官方原版客户端、全部运行库、资源文件及原生库 (natives)。",
                            "Downloads and verifies the official client jar, libraries, assets, and natives.",
                        ))
                        .size(theme::FONT_BODY)
                        .color(p.text_secondary),
                    )
                    .wrap(),
                );
            }
            LoaderKind::Fabric => {
                if app.loader_loading {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(
                            RichText::new(i18n::tr(
                                "正在加载 Fabric 版本列表...",
                                "Loading Fabric versions...",
                            ))
                            .size(theme::FONT_BODY),
                        );
                    });
                } else if app.fabric_loaders.is_empty() {
                    ui.label(
                        RichText::new(i18n::tr(
                            "当前 MC 版本暂无可用的 Fabric 加载器，或加载失败。",
                            "No Fabric loader found for this version.",
                        ))
                        .size(theme::FONT_BODY)
                        .color(p.warning),
                    );
                } else {
                    let cur = app
                        .selected_fabric_loader
                        .clone()
                        .unwrap_or_else(|| i18n::tr("请选择", "Select").to_string());
                    egui::ComboBox::from_id_salt("fabric_loader_combo")
                        .width(combo_w)
                        .selected_text(cur)
                        .show_ui(ui, |ui| {
                            for entry in &app.fabric_loaders {
                                let v = &entry.loader.version;
                                let tag = if entry.loader.stable {
                                    i18n::tr("稳定版", "Stable")
                                } else {
                                    i18n::tr("测试版", "Beta")
                                };
                                let is_sel =
                                    app.selected_fabric_loader.as_deref() == Some(v.as_str());
                                if ui
                                    .selectable_label(is_sel, format!("{v} ({tag})"))
                                    .clicked()
                                {
                                    app.selected_fabric_loader = Some(v.clone());
                                }
                            }
                        });

                    ui.add_space(8.0);
                    ui.checkbox(
                        &mut app.install_fabric_api,
                        i18n::tr(
                            "同时自动安装 Fabric API 到新实例 mods/（推荐）",
                            "Auto-install Fabric API to mods/ (Recommended)",
                        ),
                    );
                    ui.add(
                        egui::Label::new(
                            RichText::new(i18n::tr(
                                "绝大多数 Fabric 模组（如 Sodium、ModMenu）均依赖 Fabric API。",
                                "Most Fabric mods (e.g. Sodium, ModMenu) require Fabric API.",
                            ))
                            .size(theme::FONT_CAPTION)
                            .color(p.text_muted),
                        )
                        .wrap(),
                    );
                }
            }
            LoaderKind::Forge => {
                if app.loader_loading {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(
                            RichText::new(i18n::tr(
                                "正在加载 Forge 版本列表...",
                                "Loading Forge versions...",
                            ))
                            .size(theme::FONT_BODY),
                        );
                    });
                } else if app.forge_versions.is_empty() {
                    ui.label(
                        RichText::new(i18n::tr(
                            "当前 MC 版本暂无可用的 Forge 版本。",
                            "No Forge version found for this Minecraft version.",
                        ))
                        .size(theme::FONT_BODY)
                        .color(p.warning),
                    );
                } else {
                    let cur = app
                        .selected_forge_version
                        .clone()
                        .unwrap_or_else(|| i18n::tr("请选择", "Select").to_string());
                    egui::ComboBox::from_id_salt("forge_loader_combo")
                        .width(combo_w)
                        .selected_text(cur)
                        .show_ui(ui, |ui| {
                            for entry in app.forge_versions.iter().take(60) {
                                let is_sel = app.selected_forge_version.as_deref()
                                    == Some(entry.full_version.as_str());
                                if ui
                                    .selectable_label(is_sel, &entry.forge_version)
                                    .clicked()
                                {
                                    app.selected_forge_version = Some(entry.full_version.clone());
                                }
                            }
                        });
                    ui.add_space(4.0);
                    ui.add(
                        egui::Label::new(
                            RichText::new(i18n::tr(
                                "提示：Forge 将自动调用官方安装器 (--installClient) 完成重映射与库安装。",
                                "Note: Forge runs the official --installClient installer automatically.",
                            ))
                            .size(theme::FONT_CAPTION)
                            .color(p.text_muted),
                        )
                        .wrap(),
                    );
                }
            }
            LoaderKind::NeoForge => {
                if mc_to_neoforge_prefix(&mc_ver).is_none() {
                    ui.add(
                        egui::Label::new(
                            RichText::new(i18n::tr(
                                "NeoForge 仅支持 Minecraft 1.20.2 及以上版本；1.20.1 请选择 Forge。",
                                "NeoForge supports Minecraft 1.20.2+. Use Forge for 1.20.1.",
                            ))
                            .size(theme::FONT_BODY)
                            .color(p.warning),
                        )
                        .wrap(),
                    );
                } else if app.loader_loading {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(
                            RichText::new(i18n::tr(
                                "正在加载 NeoForge 版本列表...",
                                "Loading NeoForge versions...",
                            ))
                            .size(theme::FONT_BODY),
                        );
                    });
                } else if app.neoforge_versions.is_empty() {
                    ui.label(
                        RichText::new(i18n::tr(
                            "当前 MC 版本暂无可用的 NeoForge 版本。",
                            "No NeoForge version found for this Minecraft version.",
                        ))
                        .size(theme::FONT_BODY)
                        .color(p.warning),
                    );
                } else {
                    let cur = app
                        .selected_neoforge_version
                        .clone()
                        .unwrap_or_else(|| i18n::tr("请选择", "Select").to_string());
                    egui::ComboBox::from_id_salt("neoforge_loader_combo")
                        .width(combo_w)
                        .selected_text(cur)
                        .show_ui(ui, |ui| {
                            for entry in app.neoforge_versions.iter().take(60) {
                                let is_sel = app.selected_neoforge_version.as_deref()
                                    == Some(entry.version.as_str());
                                if ui.selectable_label(is_sel, &entry.version).clicked() {
                                    app.selected_neoforge_version = Some(entry.version.clone());
                                }
                            }
                        });
                    ui.add_space(4.0);
                    ui.add(
                        egui::Label::new(
                            RichText::new(i18n::tr(
                                "提示：NeoForge 将自动调用官方安装器 (--installClient) 完成安装。",
                                "Note: NeoForge runs the official --installClient installer automatically.",
                            ))
                            .size(theme::FONT_CAPTION)
                            .color(p.text_muted),
                        )
                        .wrap(),
                    );
                }
            }
        }

        ui.add_space(16.0);
        let ready = match app.selected_loader {
            LoaderKind::Vanilla => true,
            LoaderKind::Fabric => app.selected_fabric_loader.is_some(),
            LoaderKind::Forge => app.selected_forge_version.is_some(),
            LoaderKind::NeoForge => app.selected_neoforge_version.is_some(),
        };

        if primary_button(
            ui,
            ready,
            i18n::tr("开始下载并安装", "Download & Install"),
            egui::vec2(220.0, 40.0),
        )
        .clicked() {
            app.trigger_install_mc();
        }
    });
}
