use egui::RichText;

use crate::app::{InstanceTab, LauncherApp, Page};
use crate::core::minecraft::{
    clear_old_logs, clone_installed_version, delete_installed_version, rename_installed_version,
};
use crate::core::mods::{
    delete_local_mod, delete_local_resourcepack, delete_local_shader, toggle_local_mod,
    toggle_local_resourcepack, toggle_local_shader,
};
use crate::core::schematics::{delete_schematic_file, rename_schematic_file};
use crate::core::worlds::{delete_world, duplicate_world, export_world_zip, save_world_edit};
use crate::model::mods::ContentKind;
use crate::ui::{
    card_frame, config_editor, format_bytes, format_downloads, i18n, loader_badge,
    page_header_with_actions, path_row_with_actions, pill_badge, primary_button, row_right_first,
    row_right_first_with, search_text_edit, secondary_button, sub_card_frame, theme,
    truncated_label, two_column_split_with,
};

/// 实例、世界存档、光影包与本地 Mod 综合管理页面
pub fn render_versions(app: &mut LauncherApp, ui: &mut egui::Ui) {
    page_header_with_actions(
        ui,
        i18n::tr("实例 · 世界 · 光影 · 投影管理", "Instances · Worlds · Shaders · Schematics"),
        i18n::tr(
            "管理游戏实例、世界存档、本地 Mod（含重复检测）、光影包、Litematica 投影与配置文件，支持 .mrpack 整合包导出与导入",
            "Manage instances, worlds, local mods (with duplicate detection), shaders, Litematica schematics, configs, and .mrpack modpacks",
        ),
        |ui| {
            if secondary_button(ui, true, i18n::tr("刷新全部", "Refresh All")).clicked() {
                app.trigger_scan_versions();
                app.trigger_refresh_local_mods();
                app.trigger_refresh_local_shaders();
                app.trigger_refresh_local_schematics();
                app.trigger_refresh_worlds();
            }
            if secondary_button(ui, true, i18n::tr("打开 versions 目录", "Open versions/")).clicked() {
                app.open_directory(&app.config.game_dir.join("versions"));
            }
            if primary_button(
                ui,
                true,
                i18n::tr("+ 导入整合包", "+ Import Pack"),
                egui::vec2(120.0, 30.0),
            )
            .clicked()
            {
                app.trigger_pick_modpack_file();
            }
        },
    );

    two_column_split_with(
        ui,
        app,
        0.34,
        12.0,
        |ui, app| render_instances_left_column(app, ui),
        |ui, app| render_instance_right_column(app, ui),
    );
}

fn render_instances_left_column(app: &mut LauncherApp, ui: &mut egui::Ui) {
    let p = theme::current();
    card_frame(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(
            RichText::new(format!(
                "{} ({})",
                i18n::tr("本地实例", "Instances"),
                app.installed_versions.len()
            ))
            .size(theme::FONT_SECTION)
            .strong()
            .color(p.text_primary),
        );
        ui.add_space(6.0);

        if app.installed_versions.is_empty() {
            ui.label(
                RichText::new(i18n::tr(
                    "本地尚未安装任何版本。",
                    "No Minecraft instances installed yet.",
                ))
                .size(theme::FONT_BODY)
                .color(p.text_muted),
            );
            return;
        }

        let mut select_ver = None;
        let mut jump_content: Option<(String, ContentKind)> = None;
        let mut open_dir = None;
        let mut ask_delete = None;
        let mut cancel_delete = false;
        let mut do_delete = None;

        let scroll_h = (ui.available_height() - 8.0).max(160.0);
        egui::ScrollArea::vertical()
            .id_salt("installed_versions_scroll")
            .max_height(scroll_h)
            .show(ui, |ui| {
                for ver in &app.installed_versions {
                    let is_selected =
                        app.config.selected_version.as_deref() == Some(ver.id.as_str());
                    sub_card_frame(ui, is_selected, |ui| {
                        ui.set_width(ui.available_width());
                        row_right_first(
                            ui,
                            |ui| {
                                if is_selected {
                                    pill_badge(
                                        ui,
                                        i18n::tr("当前", "Active"),
                                        p.accent,
                                        p.accent_soft,
                                    );
                                }
                                loader_badge(ui, ver.loader_kind);
                            },
                            |ui| {
                                truncated_label(
                                    ui,
                                    &ver.id,
                                    theme::FONT_SECTION,
                                    p.text_primary,
                                    true,
                                );
                            },
                        );
                        truncated_label(
                            ui,
                            &format!(
                                "{}: {}",
                                i18n::tr("基础版本", "Base"),
                                ver.mc_version_hint
                            ),
                            theme::FONT_CAPTION,
                            p.text_secondary,
                            false,
                        );
                        ui.add_space(4.0);
                        ui.horizontal_wrapped(|ui| {
                            if !is_selected && ui.small_button(i18n::tr("设为当前", "Use")).clicked()
                            {
                                select_ver = Some(ver.id.clone());
                            }
                            if ui.small_button(i18n::tr("下载 Mod", "Mods")).clicked() {
                                jump_content = Some((ver.id.clone(), ContentKind::Mod));
                            }
                            if ui.small_button(i18n::tr("下载光影", "Shaders")).clicked() {
                                jump_content = Some((ver.id.clone(), ContentKind::Shader));
                            }
                            if ui.small_button(i18n::tr("打开文件夹", "Open")).clicked() {
                                open_dir = Some(ver.path.clone());
                            }
                            if app.confirm_delete_version.as_deref() == Some(ver.id.as_str()) {
                                if ui
                                    .small_button(
                                        RichText::new(i18n::tr("确认删除", "Confirm"))
                                            .color(p.danger),
                                    )
                                    .clicked()
                                {
                                    do_delete = Some(ver.id.clone());
                                }
                                if ui.small_button(i18n::tr("取消", "Cancel")).clicked() {
                                    cancel_delete = true;
                                }
                            } else if ui.small_button(i18n::tr("删除", "Delete")).clicked() {
                                ask_delete = Some(ver.id.clone());
                            }
                        });
                    });
                    ui.add_space(6.0);
                }
            });

        if let Some(v) = select_ver {
            app.config.selected_version = Some(v.clone());
            app.mod_target_version = Some(v.clone());
            app.sync_mod_filters_from_version(&v);
            app.save_config();
            app.trigger_refresh_local_mods();
            app.trigger_refresh_local_shaders();
            app.trigger_refresh_local_resourcepacks();
            app.trigger_refresh_local_schematics();
            app.trigger_refresh_worlds();
            app.refresh_instance_configs();
        }
        if let Some((v, kind)) = jump_content {
            let ctx = ui.ctx().clone();
            app.jump_to_content_for_version(&ctx, &v, kind);
        }
        if let Some(dir) = open_dir {
            app.open_directory(&dir);
        }
        if cancel_delete {
            app.confirm_delete_version = None;
        }
        if let Some(v) = ask_delete {
            app.confirm_delete_version = Some(v);
        }
        if let Some(v) = do_delete {
            app.confirm_delete_version = None;
            match delete_installed_version(&app.config.game_dir, &v) {
                Ok(()) => {
                    if app.config.selected_version.as_deref() == Some(v.as_str()) {
                        app.config.selected_version = None;
                        app.save_config();
                    }
                    app.trigger_scan_versions();
                    app.show_toast(
                        false,
                        format!("{} {v}", i18n::tr("已删除版本", "Deleted instance")),
                    );
                }
                Err(e) => app.show_toast(
                    true,
                    format!("{}: {e}", i18n::tr("删除失败", "Delete failed")),
                ),
            }
        }
    });
}

fn render_instance_right_column(app: &mut LauncherApp, ui: &mut egui::Ui) {
    card_frame(ui, |ui| {
        ui.set_width(ui.available_width());

        ui.horizontal_wrapped(|ui| {
            for (tab, lbl) in [
                (
                    InstanceTab::Mods,
                    format!("{} ({})", i18n::tr("本地 Mod", "Mods"), app.local_mods.len()),
                ),
                (
                    InstanceTab::Worlds,
                    format!("{} ({})", i18n::tr("世界存档", "Worlds"), app.worlds.len()),
                ),
                (
                    InstanceTab::Shaders,
                    format!("{} ({})", i18n::tr("光影包", "Shaders"), app.local_shaders.len()),
                ),
                (
                    InstanceTab::ResourcePacks,
                    format!(
                        "{} ({})",
                        i18n::tr("资源包", "Packs"),
                        app.local_resourcepacks.len()
                    ),
                ),
                (
                    InstanceTab::Schematics,
                    format!(
                        "{} ({})",
                        i18n::tr("投影", "Schematics"),
                        app.local_schematics.len()
                    ),
                ),
                (InstanceTab::Configs, i18n::tr("配置", "Configs").to_string()),
                (InstanceTab::Tools, i18n::tr("工具", "Tools").to_string()),
            ] {
                let sel = app.instance_tab == tab;
                if ui
                    .selectable_label(sel, RichText::new(lbl).size(theme::FONT_BODY).strong())
                    .clicked()
                {
                    app.instance_tab = tab;
                    if tab == InstanceTab::Configs && app.config_files.is_empty() {
                        app.refresh_instance_configs();
                    } else if tab == InstanceTab::Schematics {
                        app.trigger_refresh_local_schematics();
                    } else if tab == InstanceTab::ResourcePacks {
                        app.trigger_refresh_local_resourcepacks();
                    }
                }
            }
        });
        ui.separator();
        ui.add_space(4.0);

        match app.instance_tab {
            InstanceTab::Mods => render_local_mods_tab(app, ui),
            InstanceTab::Worlds => render_worlds_tab(app, ui),
            InstanceTab::Shaders => render_shaders_tab(app, ui),
            InstanceTab::ResourcePacks => render_resourcepacks_tab(app, ui),
            InstanceTab::Schematics => render_schematics_tab(app, ui),
            InstanceTab::Configs => config_editor::render_config_editor(app, ui),
            InstanceTab::Tools => render_tools_tab(app, ui),
        }
    });
}

fn render_local_mods_tab(app: &mut LauncherApp, ui: &mut egui::Ui) {
    let p = theme::current();
    let mods_dir = app
        .config
        .mods_dir_for(app.config.selected_version.as_deref());

    path_row_with_actions(
        ui,
        i18n::tr("目录：", "Dir: "),
        &mods_dir.display().to_string(),
        |ui| {
            if ui.small_button(i18n::tr("打开目录", "Open")).clicked() {
                app.open_directory(&mods_dir);
            }
            if ui.small_button(i18n::tr("检测重复 Mod", "Scan Dupes")).clicked() {
                app.trigger_scan_local_mod_duplicates();
                app.show_toast(
                    false,
                    i18n::tr(
                        "正在扫描当前实例的重复 Mod 与互斥冲突...",
                        "Scanning for duplicate and conflicting mods...",
                    ),
                );
            }
            if let Some(vid) = app.config.selected_version.clone() {
                if ui.small_button(i18n::tr("下载更多 Mod", "Get Mods")).clicked() {
                    let ctx = ui.ctx().clone();
                    app.jump_to_content_for_version(&ctx, &vid, ContentKind::Mod);
                }
            }
        },
    );
    ui.add_space(6.0);

    // 重复或互斥 Mod 检测提示卡（支持一键禁用多余旧版）
    let mut dup_paths = std::collections::HashSet::new();
    for g in &app.local_mod_duplicates {
        for (_, path, _) in &g.files {
            dup_paths.insert(path.clone());
        }
    }
    if !app.local_mod_duplicates.is_empty() {
        let mut disable_extras = false;
        sub_card_frame(ui, false, |ui| {
            ui.set_width(ui.available_width());
            row_right_first(
                ui,
                |ui| {
                    if ui
                        .small_button(
                            RichText::new(i18n::tr("一键禁用重复旧版", "Disable Older Dupes"))
                                .color(p.warning),
                        )
                        .clicked()
                    {
                        disable_extras = true;
                    }
                },
                |ui| {
                    truncated_label(
                        ui,
                        &format!(
                            "{} {} {}",
                            i18n::tr("检测到", "Found"),
                            app.local_mod_duplicates.len(),
                            i18n::tr("组重复或互斥 Mod", "duplicate/conflict groups")
                        ),
                        theme::FONT_CAPTION,
                        p.warning,
                        true,
                    );
                },
            );
            ui.add_space(3.0);
            for g in app.local_mod_duplicates.iter().take(6) {
                let file_list: Vec<String> = g
                    .files
                    .iter()
                    .map(|(n, _, en)| {
                        if *en {
                            n.clone()
                        } else {
                            format!("{n}[{}]", i18n::tr("已禁", "off"))
                        }
                    })
                    .collect();
                ui.label(
                    RichText::new(format!("• {} → {}", g.mod_id, file_list.join(" / ")))
                        .size(theme::FONT_BADGE)
                        .color(p.text_secondary),
                );
            }
        });
        ui.add_space(6.0);

        if disable_extras {
            let mut disabled_count = 0usize;
            for g in &app.local_mod_duplicates {
                if g.is_mutually_exclusive {
                    continue;
                }
                let mut enabled_files: Vec<(std::time::SystemTime, std::path::PathBuf)> = g
                    .files
                    .iter()
                    .filter(|(_, _, en)| *en)
                    .map(|(_, path, _)| {
                        let mtime = std::fs::metadata(path)
                            .and_then(|m| m.modified())
                            .unwrap_or(std::time::UNIX_EPOCH);
                        (mtime, path.clone())
                    })
                    .collect();
                if enabled_files.len() <= 1 {
                    continue;
                }
                // 保留修改时间最新的一份，其余禁用
                enabled_files.sort_by_key(|a| std::cmp::Reverse(a.0));
                for (_, old_path) in enabled_files.into_iter().skip(1) {
                    if toggle_local_mod(&old_path).is_ok() {
                        disabled_count += 1;
                    }
                }
            }
            app.trigger_refresh_local_mods();
            if disabled_count > 0 {
                app.show_toast(
                    false,
                    format!(
                        "{} {disabled_count}",
                        i18n::tr("已自动禁用重复旧版 Mod：", "Disabled older duplicate mods:")
                    ),
                );
            } else {
                app.show_toast(
                    false,
                    i18n::tr(
                        "互斥冲突组需你手动决定保留哪一个，其余已处理",
                        "Mutually exclusive groups require manual choice",
                    ),
                );
            }
        }
    }

    if app.local_mods.is_empty() {
        ui.label(
            RichText::new(i18n::tr("当前版本 mods 目录为空。", "No mods in this instance."))
                .size(theme::FONT_BODY)
                .color(p.text_muted),
        );
        return;
    }

    let mut toggle_path = None;
    let mut ask_delete_mod = None;
    let mut cancel_delete_mod = false;
    let mut do_delete_mod = None;

    let scroll_h = (ui.available_height() - 8.0).max(160.0);
    egui::ScrollArea::vertical()
        .id_salt("local_mods_scroll")
        .max_height(scroll_h)
        .show(ui, |ui| {
            for m in &app.local_mods {
                sub_card_frame(ui, m.enabled, |ui| {
                    ui.set_width(ui.available_width());
                    row_right_first(
                        ui,
                        |ui| {
                            pill_badge(
                                ui,
                                if m.enabled {
                                    i18n::tr("已启用", "Enabled")
                                } else {
                                    i18n::tr("已禁用", "Disabled")
                                },
                                if m.enabled { p.success } else { p.warning },
                                if m.enabled {
                                    p.accent_soft
                                } else {
                                    theme::mix_color(p.surface, p.warning, 0.2)
                                },
                            );
                            if dup_paths.contains(&m.path) {
                                pill_badge(
                                    ui,
                                    i18n::tr("重复", "Duplicate"),
                                    p.danger,
                                    theme::mix_color(p.surface, p.danger, 0.18),
                                );
                            }
                        },
                        |ui| {
                            truncated_label(
                                ui,
                                &m.file_name,
                                theme::FONT_BODY,
                                if m.enabled { p.text_primary } else { p.text_muted },
                                m.enabled,
                            );
                        },
                    );
                    ui.add_space(4.0);
                    row_right_first(
                        ui,
                        |ui| {
                            if app.confirm_delete_mod.as_ref() == Some(&m.path) {
                                if ui
                                    .small_button(
                                        RichText::new(i18n::tr("确认删", "Confirm"))
                                            .color(p.danger),
                                    )
                                    .clicked()
                                {
                                    do_delete_mod = Some(m.path.clone());
                                }
                                if ui.small_button(i18n::tr("取消", "Cancel")).clicked() {
                                    cancel_delete_mod = true;
                                }
                            } else if ui.small_button(i18n::tr("删除", "Delete")).clicked() {
                                ask_delete_mod = Some(m.path.clone());
                            }

                            let toggle_txt = if m.enabled {
                                i18n::tr("禁用", "Disable")
                            } else {
                                i18n::tr("启用", "Enable")
                            };
                            if ui.small_button(toggle_txt).clicked() {
                                toggle_path = Some(m.path.clone());
                            }
                        },
                        |ui| {
                            truncated_label(
                                ui,
                                &format_bytes(m.size_bytes),
                                theme::FONT_CAPTION,
                                p.text_secondary,
                                false,
                            );
                        },
                    );
                });
                ui.add_space(5.0);
            }
        });

    if cancel_delete_mod {
        app.confirm_delete_mod = None;
    }
    if let Some(path) = ask_delete_mod {
        app.confirm_delete_mod = Some(path);
    }
    if let Some(path) = toggle_path {
        match toggle_local_mod(&path) {
            Ok(()) => app.trigger_refresh_local_mods(),
            Err(e) => app.show_toast(
                true,
                format!("{}: {e}", i18n::tr("切换 Mod 状态失败", "Toggle mod failed")),
            ),
        }
    }
    if let Some(path) = do_delete_mod {
        app.confirm_delete_mod = None;
        match delete_local_mod(&path) {
            Ok(()) => {
                app.trigger_refresh_local_mods();
                app.show_toast(false, i18n::tr("已删除 Mod 文件", "Mod file deleted"));
            }
            Err(e) => app.show_toast(
                true,
                format!("{}: {e}", i18n::tr("删除 Mod 失败", "Delete mod failed")),
            ),
        }
    }
}

fn render_worlds_tab(app: &mut LauncherApp, ui: &mut egui::Ui) {
    let p = theme::current();
    let saves_dir = app
        .config
        .saves_dir_for(app.config.selected_version.as_deref());

    ui.horizontal_wrapped(|ui| {
        if primary_button(
            ui,
            true,
            i18n::tr("+ 导入世界 (.zip)", "+ Import World (.zip)"),
            egui::vec2(140.0, 28.0),
        )
        .clicked()
        {
            app.trigger_pick_and_import_world();
        }
        if secondary_button(ui, true, i18n::tr("打开 saves", "Open saves/")).clicked() {
            app.open_directory(&saves_dir);
        }
        if secondary_button(ui, true, i18n::tr("刷新世界", "Refresh")).clicked() {
            app.trigger_refresh_worlds();
        }
        if secondary_button(ui, true, i18n::tr("去下载中心找世界", "Browse Worlds")).clicked() {
            let ctx = ui.ctx().clone();
            if let Some(vid) = app.config.selected_version.clone() {
                app.jump_to_content_for_version(&ctx, &vid, ContentKind::World);
            } else {
                app.content_kind = ContentKind::World;
                app.switch_page(&ctx, Page::DownloadMods);
            }
        }
    });
    path_row_with_actions(
        ui,
        i18n::tr("存档目录：", "Saves: "),
        &saves_dir.display().to_string(),
        |_| {},
    );
    ui.add_space(6.0);

    let scroll_h = (ui.available_height() - 8.0).max(160.0);
    egui::ScrollArea::vertical()
        .id_salt("worlds_tab_scroll")
        .max_height(scroll_h)
        .show(ui, |ui| {
            // 1. 世界属性编辑器
            if let Some((world_path, mut patch)) = app.editing_world.clone() {
                let mut keep_editing = true;
                let mut do_save = false;

                sub_card_frame(ui, true, |ui| {
                    ui.set_width(ui.available_width());
                    let folder_disp = world_path
                        .file_name()
                        .and_then(|s| s.to_str())
                        .unwrap_or("");
                    truncated_label(
                        ui,
                        &format!("{} ({folder_disp})", i18n::tr("正在编辑世界属性", "Editing World")),
                        theme::FONT_BODY,
                        p.accent,
                        true,
                    );
                    ui.add_space(4.0);

                    let name_w = (ui.available_width() - 90.0).clamp(140.0, 340.0);
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(i18n::tr("世界名称：", "Name:")).size(theme::FONT_BODY));
                        ui.add(
                            egui::TextEdit::singleline(&mut patch.level_name)
                                .desired_width(name_w),
                        );
                    });
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new(i18n::tr("游戏模式：", "Mode:")).size(theme::FONT_BODY));
                        for (val, lbl) in [
                            (0, i18n::tr("生存", "Survival")),
                            (1, i18n::tr("创造", "Creative")),
                            (2, i18n::tr("冒险", "Adventure")),
                            (3, i18n::tr("旁观", "Spectator")),
                        ] {
                            ui.radio_value(&mut patch.game_type, val, lbl);
                        }
                    });
                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            RichText::new(i18n::tr("游戏难度：", "Difficulty:"))
                                .size(theme::FONT_BODY),
                        );
                        for (val, lbl) in [
                            (0, i18n::tr("和平", "Peaceful")),
                            (1, i18n::tr("简单", "Easy")),
                            (2, i18n::tr("普通", "Normal")),
                            (3, i18n::tr("困难", "Hard")),
                        ] {
                            ui.radio_value(&mut patch.difficulty, val, lbl);
                        }
                    });
                    ui.horizontal_wrapped(|ui| {
                        ui.checkbox(
                            &mut patch.allow_commands,
                            i18n::tr("允许作弊 (指令)", "Allow Cheats"),
                        );
                        ui.checkbox(&mut patch.raining, i18n::tr("下雨", "Rain"));
                        ui.checkbox(&mut patch.thundering, i18n::tr("雷暴", "Thunder"));
                    });
                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            RichText::new(i18n::tr("世界时间 (Tick)：", "Time (Ticks):"))
                                .size(theme::FONT_BODY),
                        );
                        ui.add(egui::DragValue::new(&mut patch.day_time).range(0..=i64::MAX));
                        if ui.small_button(i18n::tr("清晨", "Dawn")).clicked() {
                            patch.day_time = 1000;
                        }
                        if ui.small_button(i18n::tr("正午", "Noon")).clicked() {
                            patch.day_time = 6000;
                        }
                        if ui.small_button(i18n::tr("黄昏", "Dusk")).clicked() {
                            patch.day_time = 13000;
                        }
                        if ui.small_button(i18n::tr("午夜", "Midnight")).clicked() {
                            patch.day_time = 18000;
                        }
                    });
                    ui.add_space(6.0);
                    ui.horizontal_wrapped(|ui| {
                        if primary_button(
                            ui,
                            true,
                            i18n::tr("保存修改到 level.dat", "Save to level.dat"),
                            egui::vec2(150.0, 28.0),
                        )
                        .clicked()
                        {
                            do_save = true;
                        }
                        if secondary_button(ui, true, i18n::tr("取消", "Cancel")).clicked() {
                            keep_editing = false;
                        }
                    });
                });

                if do_save {
                    match save_world_edit(&world_path, &patch) {
                        Ok(()) => {
                            app.editing_world = None;
                            app.trigger_refresh_worlds();
                            app.show_toast(
                                false,
                                i18n::tr(
                                    "已保存世界配置（原 level.dat 已自动备份为 level.dat.bak）",
                                    "World saved (level.dat.bak backup created)",
                                ),
                            );
                        }
                        Err(e) => app.show_toast(
                            true,
                            format!("{}: {e}", i18n::tr("保存世界失败", "Save world failed")),
                        ),
                    }
                } else if keep_editing {
                    app.editing_world = Some((world_path, patch));
                } else {
                    app.editing_world = None;
                }
                ui.add_space(8.0);
            }

            // 2. 本地世界列表
            if app.worlds.is_empty() {
                ui.label(
                    RichText::new(i18n::tr(
                        "当前实例 saves/ 暂无世界存档，可通过上方导入或下方下载。",
                        "No worlds in saves/. Import a zip above or download below.",
                    ))
                    .size(theme::FONT_BODY)
                    .color(p.text_muted),
                );
            } else {
                let mut start_edit = None;
                let mut open_world_dir = None;
                let mut do_dup = None;
                let mut do_export = None;
                let mut ask_del = None;
                let mut cancel_del = false;
                let mut do_del = None;

                for w in &app.worlds {
                    sub_card_frame(ui, false, |ui| {
                        ui.set_width(ui.available_width());
                        row_right_first(
                            ui,
                            |ui| {
                                if w.hardcore {
                                    pill_badge(
                                        ui,
                                        i18n::tr("极限", "Hardcore"),
                                        p.danger,
                                        theme::mix_color(p.surface, p.danger, 0.18),
                                    );
                                }
                                pill_badge(
                                    ui,
                                    w.difficulty_label(),
                                    p.accent_blue,
                                    theme::mix_color(p.surface, p.accent_blue, 0.16),
                                );
                                pill_badge(ui, w.game_type_label(), p.accent, p.accent_soft);
                            },
                            |ui| {
                                truncated_label(
                                    ui,
                                    &w.level_name,
                                    theme::FONT_SECTION,
                                    p.text_primary,
                                    true,
                                );
                            },
                        );
                        let seed_txt = w
                            .seed
                            .map(|s| s.to_string())
                            .unwrap_or_else(|| i18n::tr("未知", "Unknown").to_string());
                        truncated_label(
                            ui,
                            &format!(
                                "{}: {} · {}: {} · {}: {} · {}",
                                i18n::tr("目录", "Dir"),
                                w.folder_name,
                                i18n::tr("版本", "Ver"),
                                w.mc_version,
                                i18n::tr("种子", "Seed"),
                                seed_txt,
                                format_bytes(w.size_bytes)
                            ),
                            theme::FONT_CAPTION,
                            p.text_secondary,
                            false,
                        );
                        ui.add_space(4.0);
                        ui.horizontal_wrapped(|ui| {
                            if ui.small_button(i18n::tr("编辑属性", "Edit")).clicked() {
                                start_edit = Some((w.path.clone(), w.to_edit_patch()));
                            }
                            if ui.small_button(i18n::tr("导出备份 .zip", "Export .zip")).clicked()
                            {
                                do_export = Some((w.path.clone(), w.folder_name.clone()));
                            }
                            if ui.small_button(i18n::tr("复制世界", "Duplicate")).clicked() {
                                do_dup = Some(w.path.clone());
                            }
                            if ui.small_button(i18n::tr("打开文件夹", "Open")).clicked() {
                                open_world_dir = Some(w.path.clone());
                            }
                            if app.confirm_delete_world.as_ref() == Some(&w.path) {
                                if ui
                                    .small_button(
                                        RichText::new(i18n::tr("确认删除", "Confirm"))
                                            .color(p.danger),
                                    )
                                    .clicked()
                                {
                                    do_del = Some(w.path.clone());
                                }
                                if ui.small_button(i18n::tr("取消", "Cancel")).clicked() {
                                    cancel_del = true;
                                }
                            } else if ui.small_button(i18n::tr("删除", "Delete")).clicked() {
                                ask_del = Some(w.path.clone());
                            }
                        });
                    });
                    ui.add_space(5.0);
                }

                if let Some(pair) = start_edit {
                    app.editing_world = Some(pair);
                }
                if let Some(path) = open_world_dir {
                    app.open_directory(&path);
                }
                if let Some(path) = do_dup {
                    match duplicate_world(&path, &saves_dir) {
                        Ok(name) => {
                            app.trigger_refresh_worlds();
                            app.show_toast(
                                false,
                                format!("{} {name}", i18n::tr("已复制世界副本：", "Duplicated world:")),
                            );
                        }
                        Err(e) => app.show_toast(
                            true,
                            format!("{}: {e}", i18n::tr("复制世界失败", "Duplicate failed")),
                        ),
                    }
                }
                if let Some((path, name)) = do_export {
                    let backup_dir = app.config.game_dir.join("backups");
                    let dest_zip = backup_dir.join(format!("{name}.zip"));
                    match export_world_zip(&path, &dest_zip) {
                        Ok(()) => {
                            app.open_directory(&backup_dir);
                            app.show_toast(
                                false,
                                format!(
                                    "{} {}",
                                    i18n::tr("已导出世界备份到", "Exported world to"),
                                    dest_zip.display()
                                ),
                            );
                        }
                        Err(e) => app.show_toast(
                            true,
                            format!("{}: {e}", i18n::tr("导出世界失败", "Export failed")),
                        ),
                    }
                }
                if cancel_del {
                    app.confirm_delete_world = None;
                }
                if let Some(path) = ask_del {
                    app.confirm_delete_world = Some(path);
                }
                if let Some(path) = do_del {
                    app.confirm_delete_world = None;
                    match delete_world(&path) {
                        Ok(()) => {
                            app.trigger_refresh_worlds();
                            app.show_toast(false, i18n::tr("已删除世界存档", "World deleted"));
                        }
                        Err(e) => app.show_toast(
                            true,
                            format!("{}: {e}", i18n::tr("删除世界失败", "Delete failed")),
                        ),
                    }
                }
            }

            ui.add_space(10.0);
            // 3. 在线快捷下载或通过 URL 导入世界地图
            sub_card_frame(ui, false, |ui| {
                ui.set_width(ui.available_width());
                ui.label(
                    RichText::new(i18n::tr(
                        "在线快捷下载世界地图（自动解压导入 saves/）",
                        "Quick Download World (extracts into saves/)",
                    ))
                    .size(theme::FONT_BODY)
                    .strong()
                    .color(p.text_primary),
                );
                ui.add_space(4.0);

                row_right_first_with(
                    ui,
                    app,
                    |ui, app| {
                        if secondary_button(
                            ui,
                            !app.world_url_input.trim().is_empty(),
                            i18n::tr("URL 下载导入", "Import URL"),
                        )
                        .clicked()
                        {
                            let u = app.world_url_input.clone();
                            app.trigger_download_world_from_url(u, "url_world.zip".to_string());
                        }
                    },
                    |ui, app| {
                        ui.add(
                            egui::TextEdit::singleline(&mut app.world_url_input)
                                .hint_text(i18n::tr(
                                    "粘贴世界压缩包 .zip 直链 URL",
                                    "Paste a direct world .zip URL",
                                ))
                                .desired_width(ui.available_width()),
                        );
                    },
                );

                ui.add_space(4.0);
                row_right_first_with(
                    ui,
                    app,
                    |ui, app| {
                        if secondary_button(
                            ui,
                            !app.world_searching,
                            i18n::tr("搜索 CF 世界", "Search CF Worlds"),
                        )
                        .clicked()
                        {
                            app.trigger_search_online_worlds();
                        }
                    },
                    |ui, app| {
                        let w = ui.available_width();
                        search_text_edit(
                            ui,
                            &mut app.world_search_query,
                            i18n::tr(
                                "CurseForge 世界关键词 / 数字 ID / 留空看热门",
                                "CurseForge world keyword / ID / blank for featured",
                            ),
                            w,
                        );
                    },
                );

                if let Some(notice) = &app.world_search_notice {
                    ui.add(
                        egui::Label::new(
                            RichText::new(notice)
                                .size(theme::FONT_CAPTION)
                                .color(p.accent_blue),
                        )
                        .wrap(),
                    );
                }

                let mut picked_world = None;
                for w in app.world_search_results.iter().take(6) {
                    let (summary_txt, _) = app.get_display_summary(w);
                    ui.add_space(4.0);
                    row_right_first(
                        ui,
                        |ui| {
                            if ui.small_button(i18n::tr("查看文件", "Files")).clicked() {
                                picked_world = Some(w.clone());
                            }
                            pill_badge(
                                ui,
                                &format!("⬇ {}", format_downloads(w.downloads)),
                                p.accent,
                                p.accent_soft,
                            );
                        },
                        |ui| {
                            truncated_label(
                                ui,
                                &w.name,
                                theme::FONT_BODY,
                                p.text_primary,
                                true,
                            );
                        },
                    );
                    if !summary_txt.is_empty() {
                        truncated_label(
                            ui,
                            &summary_txt,
                            theme::FONT_CAPTION,
                            p.text_secondary,
                            false,
                        );
                    }
                }
                if let Some(w) = picked_world {
                    let id = w.id.clone();
                    app.selected_online_world = Some(w);
                    app.trigger_fetch_online_world_files(id);
                }

                if let Some(sel_w) = &app.selected_online_world {
                    ui.add_space(6.0);
                    truncated_label(
                        ui,
                        &format!(
                            "{} ({})",
                            i18n::tr("可下载版本", "Files"),
                            sel_w.name
                        ),
                        theme::FONT_CAPTION,
                        p.accent,
                        true,
                    );
                    let mut dl_file = None;
                    for f in app.online_world_files.iter().take(4) {
                        row_right_first(
                            ui,
                            |ui| {
                                if f.download_url.is_some()
                                    && ui.small_button(i18n::tr("下载导入", "Download")).clicked()
                                {
                                    dl_file = Some(f.clone());
                                }
                            },
                            |ui| {
                                truncated_label(
                                    ui,
                                    &f.file_name,
                                    theme::FONT_CAPTION,
                                    p.text_primary,
                                    false,
                                );
                            },
                        );
                    }
                    if let Some(f) = dl_file {
                        app.trigger_download_and_import_world(f);
                    }
                }
            });
        });
}

fn render_shaders_tab(app: &mut LauncherApp, ui: &mut egui::Ui) {
    let p = theme::current();
    let shader_dir = app
        .config
        .shaderpacks_dir_for(app.config.selected_version.as_deref());

    path_row_with_actions(
        ui,
        i18n::tr("目录：", "Dir: "),
        &shader_dir.display().to_string(),
        |ui| {
            if ui.small_button(i18n::tr("打开目录", "Open")).clicked() {
                app.open_directory(&shader_dir);
            }
            if let Some(vid) = app.config.selected_version.clone() {
                if ui.small_button(i18n::tr("去下载光影包", "Get Shaders")).clicked() {
                    let ctx = ui.ctx().clone();
                    app.jump_to_content_for_version(&ctx, &vid, ContentKind::Shader);
                }
            }
        },
    );
    ui.add_space(6.0);

    if app.local_shaders.is_empty() {
        ui.label(
            RichText::new(i18n::tr(
                "当前实例 shaderpacks/ 为空，可点击右上角“去下载光影包”。",
                "No shaders in shaderpacks/. Click Get Shaders above.",
            ))
            .size(theme::FONT_BODY)
            .color(p.text_muted),
        );
        return;
    }

    let mut toggle_path = None;
    let mut ask_del = None;
    let mut cancel_del = false;
    let mut do_del = None;

    let scroll_h = (ui.available_height() - 8.0).max(160.0);
    egui::ScrollArea::vertical()
        .id_salt("local_shaders_scroll")
        .max_height(scroll_h)
        .show(ui, |ui| {
            for s in &app.local_shaders {
                sub_card_frame(ui, s.enabled, |ui| {
                    ui.set_width(ui.available_width());
                    row_right_first(
                        ui,
                        |ui| {
                            pill_badge(
                                ui,
                                if s.enabled {
                                    i18n::tr("已启用", "Enabled")
                                } else {
                                    i18n::tr("已禁用", "Disabled")
                                },
                                if s.enabled { p.success } else { p.warning },
                                if s.enabled {
                                    p.accent_soft
                                } else {
                                    theme::mix_color(p.surface, p.warning, 0.2)
                                },
                            );
                        },
                        |ui| {
                            truncated_label(
                                ui,
                                &s.file_name,
                                theme::FONT_BODY,
                                if s.enabled { p.text_primary } else { p.text_muted },
                                s.enabled,
                            );
                        },
                    );
                    ui.add_space(4.0);
                    let meta_txt = if s.is_dir {
                        i18n::tr("解压目录", "Folder").to_string()
                    } else {
                        format_bytes(s.size_bytes)
                    };
                    row_right_first(
                        ui,
                        |ui| {
                            if app.confirm_delete_shader.as_ref() == Some(&s.path) {
                                if ui
                                    .small_button(
                                        RichText::new(i18n::tr("确认删", "Confirm"))
                                            .color(p.danger),
                                    )
                                    .clicked()
                                {
                                    do_del = Some(s.path.clone());
                                }
                                if ui.small_button(i18n::tr("取消", "Cancel")).clicked() {
                                    cancel_del = true;
                                }
                            } else if ui.small_button(i18n::tr("删除", "Delete")).clicked() {
                                ask_del = Some(s.path.clone());
                            }

                            if !s.is_dir {
                                let txt = if s.enabled {
                                    i18n::tr("禁用", "Disable")
                                } else {
                                    i18n::tr("启用", "Enable")
                                };
                                if ui.small_button(txt).clicked() {
                                    toggle_path = Some(s.path.clone());
                                }
                            }
                        },
                        |ui| {
                            truncated_label(
                                ui,
                                &meta_txt,
                                theme::FONT_CAPTION,
                                p.text_secondary,
                                false,
                            );
                        },
                    );
                });
                ui.add_space(5.0);
            }
        });

    if cancel_del {
        app.confirm_delete_shader = None;
    }
    if let Some(path) = ask_del {
        app.confirm_delete_shader = Some(path);
    }
    if let Some(path) = toggle_path {
        match toggle_local_shader(&path) {
            Ok(()) => app.trigger_refresh_local_shaders(),
            Err(e) => app.show_toast(
                true,
                format!("{}: {e}", i18n::tr("切换光影状态失败", "Toggle shader failed")),
            ),
        }
    }
    if let Some(path) = do_del {
        app.confirm_delete_shader = None;
        match delete_local_shader(&path) {
            Ok(()) => {
                app.trigger_refresh_local_shaders();
                app.show_toast(false, i18n::tr("已删除光影包", "Shader deleted"));
            }
            Err(e) => app.show_toast(
                true,
                format!("{}: {e}", i18n::tr("删除光影包失败", "Delete shader failed")),
            ),
        }
    }
}

/// 实例内材质包 / 资源包管理标签页
fn render_resourcepacks_tab(app: &mut LauncherApp, ui: &mut egui::Ui) {
    let p = theme::current();
    let rp_dir = app
        .config
        .resourcepacks_dir_for(app.config.selected_version.as_deref());

    path_row_with_actions(
        ui,
        i18n::tr("目录：", "Dir: "),
        &rp_dir.display().to_string(),
        |ui| {
            if ui.small_button(i18n::tr("打开目录", "Open")).clicked() {
                let _ = std::fs::create_dir_all(&rp_dir);
                app.open_directory(&rp_dir);
            }
            if ui.small_button(i18n::tr("刷新", "Refresh")).clicked() {
                app.trigger_refresh_local_resourcepacks();
            }
            if let Some(vid) = app.config.selected_version.clone() {
                if ui.small_button(i18n::tr("下载资源包", "Get Packs")).clicked() {
                    let ctx = ui.ctx().clone();
                    app.jump_to_content_for_version(&ctx, &vid, ContentKind::ResourcePack);
                }
            }
        },
    );
    ui.add_space(6.0);

    if app.local_resourcepacks.is_empty() {
        ui.label(
            RichText::new(i18n::tr(
                "当前实例 resourcepacks/ 为空，可前往「内容下载中心 → 材质/资源包」下载。",
                "No resource packs found. Browse Resource Packs under Downloads.",
            ))
            .size(theme::FONT_BODY)
            .color(p.text_muted),
        );
        return;
    }

    let mut toggle_path = None;
    let mut ask_del = None;
    let mut cancel_del = false;
    let mut do_del = None;

    let scroll_h = (ui.available_height() - 8.0).max(160.0);
    egui::ScrollArea::vertical()
        .id_salt("local_rp_scroll")
        .max_height(scroll_h)
        .show(ui, |ui| {
            for s in &app.local_resourcepacks {
                sub_card_frame(ui, s.enabled, |ui| {
                    ui.set_width(ui.available_width());
                    row_right_first(
                        ui,
                        |ui| {
                            pill_badge(
                                ui,
                                if s.enabled {
                                    i18n::tr("已启用", "Enabled")
                                } else {
                                    i18n::tr("已禁用", "Disabled")
                                },
                                if s.enabled { p.success } else { p.warning },
                                if s.enabled {
                                    p.accent_soft
                                } else {
                                    theme::mix_color(p.surface, p.warning, 0.2)
                                },
                            );
                        },
                        |ui| {
                            truncated_label(
                                ui,
                                &s.file_name,
                                theme::FONT_BODY,
                                if s.enabled { p.text_primary } else { p.text_muted },
                                s.enabled,
                            );
                        },
                    );
                    ui.add_space(4.0);
                    let meta_txt = if s.is_dir {
                        i18n::tr("解压目录", "Folder").to_string()
                    } else {
                        format_bytes(s.size_bytes)
                    };
                    row_right_first(
                        ui,
                        |ui| {
                            if app.confirm_delete_rp.as_ref() == Some(&s.path) {
                                if ui
                                    .small_button(
                                        RichText::new(i18n::tr("确认删", "Confirm"))
                                            .color(p.danger),
                                    )
                                    .clicked()
                                {
                                    do_del = Some(s.path.clone());
                                }
                                if ui.small_button(i18n::tr("取消", "Cancel")).clicked() {
                                    cancel_del = true;
                                }
                            } else if ui.small_button(i18n::tr("删除", "Delete")).clicked() {
                                ask_del = Some(s.path.clone());
                            }
                            if !s.is_dir {
                                let txt = if s.enabled {
                                    i18n::tr("禁用", "Disable")
                                } else {
                                    i18n::tr("启用", "Enable")
                                };
                                if ui.small_button(txt).clicked() {
                                    toggle_path = Some(s.path.clone());
                                }
                            }
                        },
                        |ui| {
                            truncated_label(
                                ui,
                                &meta_txt,
                                theme::FONT_CAPTION,
                                p.text_secondary,
                                false,
                            );
                        },
                    );
                });
                ui.add_space(5.0);
            }
        });

    if cancel_del {
        app.confirm_delete_rp = None;
    }
    if let Some(path) = ask_del {
        app.confirm_delete_rp = Some(path);
    }
    if let Some(path) = toggle_path {
        match toggle_local_resourcepack(&path) {
            Ok(()) => app.trigger_refresh_local_resourcepacks(),
            Err(e) => app.show_toast(
                true,
                format!("{}: {e}", i18n::tr("切换资源包失败", "Toggle pack failed")),
            ),
        }
    }
    if let Some(path) = do_del {
        app.confirm_delete_rp = None;
        match delete_local_resourcepack(&path) {
            Ok(()) => {
                app.trigger_refresh_local_resourcepacks();
                app.show_toast(false, i18n::tr("已删除资源包", "Resource pack deleted"));
            }
            Err(e) => app.show_toast(
                true,
                format!("{}: {e}", i18n::tr("删除资源包失败", "Delete pack failed")),
            ),
        }
    }
}

fn render_tools_tab(app: &mut LauncherApp, ui: &mut egui::Ui) {
    let p = theme::current();
    let Some(vid) = app.config.selected_version.clone() else {
        ui.label(
            RichText::new(i18n::tr("请先在左侧选择一个实例。", "Select an instance on the left."))
                .size(theme::FONT_BODY)
                .color(p.text_muted),
        );
        return;
    };
    let run_dir = app.config.run_dir_for(&vid);

    let scroll_h = (ui.available_height() - 8.0).max(160.0);
    egui::ScrollArea::vertical()
        .id_salt("instance_tools_scroll")
        .max_height(scroll_h)
        .show(ui, |ui| {
            // 1. 实例基本操作（复制/重命名）
            sub_card_frame(ui, false, |ui| {
                ui.set_width(ui.available_width());
                truncated_label(
                    ui,
                    &format!("{}: {vid}", i18n::tr("当前操作实例", "Instance")),
                    theme::FONT_SECTION,
                    p.accent,
                    true,
                );
                truncated_label(
                    ui,
                    &format!("{}: {}", i18n::tr("运行根目录", "Run Dir"), run_dir.display()),
                    theme::FONT_CAPTION,
                    p.text_muted,
                    false,
                );
                ui.add_space(6.0);

                // 复制实例
                row_right_first_with(
                    ui,
                    app,
                    |ui, app| {
                        if secondary_button(
                            ui,
                            !app.clone_name_input.trim().is_empty(),
                            i18n::tr("复制实例", "Duplicate"),
                        )
                        .clicked()
                        {
                            let dst = app.clone_name_input.trim().to_string();
                            match clone_installed_version(&app.config.game_dir, &vid, &dst) {
                                Ok(()) => {
                                    app.clone_name_input.clear();
                                    app.trigger_scan_versions();
                                    app.show_toast(
                                        false,
                                        format!("{} {dst}", i18n::tr("已复制实例：", "Cloned:")),
                                    );
                                }
                                Err(e) => app.show_toast(
                                    true,
                                    format!("{}: {e}", i18n::tr("复制失败", "Clone failed")),
                                ),
                            }
                        }
                    },
                    |ui, app| {
                        ui.label(
                            RichText::new(i18n::tr("复制为新实例：", "Clone as:"))
                                .size(theme::FONT_BODY),
                        );
                        ui.add(
                            egui::TextEdit::singleline(&mut app.clone_name_input)
                                .hint_text(format!("{vid}-copy"))
                                .desired_width(ui.available_width()),
                        );
                    },
                );

                ui.add_space(4.0);

                // 重命名实例
                row_right_first_with(
                    ui,
                    app,
                    |ui, app| {
                        if secondary_button(
                            ui,
                            !app.rename_name_input.trim().is_empty(),
                            i18n::tr("重命名", "Rename"),
                        )
                        .clicked()
                        {
                            let new_id = app.rename_name_input.trim().to_string();
                            match rename_installed_version(&app.config.game_dir, &vid, &new_id) {
                                Ok(()) => {
                                    app.rename_name_input.clear();
                                    app.config.selected_version = Some(new_id.clone());
                                    app.mod_target_version = Some(new_id.clone());
                                    app.save_config();
                                    app.trigger_scan_versions();
                                    app.show_toast(
                                        false,
                                        format!(
                                            "{} {new_id}",
                                            i18n::tr("已重命名为：", "Renamed to:")
                                        ),
                                    );
                                }
                                Err(e) => app.show_toast(
                                    true,
                                    format!("{}: {e}", i18n::tr("重命名失败", "Rename failed")),
                                ),
                            }
                        }
                    },
                    |ui, app| {
                        ui.label(
                            RichText::new(i18n::tr("重命名此实例：", "Rename to:"))
                                .size(theme::FONT_BODY),
                        );
                        ui.add(
                            egui::TextEdit::singleline(&mut app.rename_name_input)
                                .hint_text(i18n::tr("输入新实例名称", "New instance name"))
                                .desired_width(ui.available_width()),
                        );
                    },
                );
            });

            ui.add_space(8.0);

            // 2. 导出 / 导入通用整合包 (.mrpack)
            sub_card_frame(ui, app.show_export_pack, |ui| {
                ui.set_width(ui.available_width());
                row_right_first(
                    ui,
                    |ui| {
                        let toggle_lbl = if app.show_export_pack {
                            i18n::tr("收起", "Collapse")
                        } else {
                            i18n::tr("展开导出选项", "Export Options")
                        };
                        if secondary_button(ui, true, toggle_lbl).clicked() {
                            app.show_export_pack = !app.show_export_pack;
                        }
                        if secondary_button(ui, true, i18n::tr("+ 导入整合包", "+ Import Pack"))
                            .clicked()
                        {
                            app.trigger_pick_modpack_file();
                        }
                    },
                    |ui| {
                        truncated_label(
                            ui,
                            i18n::tr(
                                "整合包导出与导入（通用 .mrpack / CurseForge .zip）",
                                "Modpack Export & Import (.mrpack / CurseForge .zip)",
                            ),
                            theme::FONT_SECTION,
                            p.text_primary,
                            true,
                        );
                    },
                );

                if app.show_export_pack {
                    ui.add_space(6.0);
                    let half_w = ((ui.available_width() - 120.0) * 0.5).clamp(110.0, 220.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new(i18n::tr("名称：", "Name:")).size(theme::FONT_BODY));
                        ui.add(
                            egui::TextEdit::singleline(&mut app.export_pack_opts.name)
                                .hint_text(i18n::tr("例如 暮星高帧整合包", "e.g. Vespera Pack"))
                                .desired_width(half_w),
                        );
                        ui.label(
                            RichText::new(i18n::tr("版本：", "Ver:")).size(theme::FONT_BODY),
                        );
                        ui.add(
                            egui::TextEdit::singleline(&mut app.export_pack_opts.version)
                                .hint_text("1.0.0")
                                .desired_width(80.0),
                        );
                        ui.label(
                            RichText::new(i18n::tr("作者：", "Author:")).size(theme::FONT_BODY),
                        );
                        ui.add(
                            egui::TextEdit::singleline(&mut app.export_pack_opts.author)
                                .hint_text(i18n::tr("可选", "Optional"))
                                .desired_width(100.0),
                        );
                    });

                    ui.add_space(4.0);
                    ui.label(
                        RichText::new(i18n::tr("整合包简介：", "Summary:")).size(theme::FONT_BODY),
                    );
                    ui.add(
                        egui::TextEdit::multiline(&mut app.export_pack_opts.summary)
                            .hint_text(i18n::tr(
                                "填写整合包说明、玩法介绍或推荐配置",
                                "Modpack overview, notes, or recommended settings",
                            ))
                            .desired_rows(2)
                            .desired_width(ui.available_width()),
                    );

                    ui.add_space(4.0);
                    ui.label(
                        RichText::new(i18n::tr("选择包含的目录与配置：", "Include Folders:"))
                            .size(theme::FONT_BODY)
                            .color(p.text_secondary),
                    );
                    ui.horizontal_wrapped(|ui| {
                        ui.checkbox(&mut app.export_pack_opts.include_mods, "mods");
                        ui.checkbox(&mut app.export_pack_opts.include_config, "config");
                        ui.checkbox(&mut app.export_pack_opts.include_shaderpacks, "shaderpacks");
                        ui.checkbox(
                            &mut app.export_pack_opts.include_resourcepacks,
                            "resourcepacks",
                        );
                        ui.checkbox(&mut app.export_pack_opts.include_options, "options.txt");
                    });

                    if !app.worlds.is_empty() {
                        ui.add_space(4.0);
                        ui.label(
                            RichText::new(i18n::tr(
                                "选择一起打包的世界存档 (overrides/saves)：",
                                "Include Worlds (overrides/saves):",
                            ))
                            .size(theme::FONT_BODY)
                            .color(p.text_secondary),
                        );
                        ui.horizontal_wrapped(|ui| {
                            for w in &app.worlds {
                                let mut checked = app
                                    .export_pack_opts
                                    .selected_worlds
                                    .iter()
                                    .any(|s| s == &w.folder_name);
                                if ui
                                    .checkbox(
                                        &mut checked,
                                        format!("{} ({})", w.level_name, w.folder_name),
                                    )
                                    .changed()
                                {
                                    if checked {
                                        app.export_pack_opts
                                            .selected_worlds
                                            .push(w.folder_name.clone());
                                    } else {
                                        app.export_pack_opts
                                            .selected_worlds
                                            .retain(|s| s != &w.folder_name);
                                    }
                                }
                            }
                        });
                    }

                    ui.add_space(6.0);
                    ui.horizontal_wrapped(|ui| {
                        let ready = !app.export_pack_opts.name.trim().is_empty();
                        if primary_button(
                            ui,
                            ready,
                            i18n::tr("生成并导出 .mrpack 整合包", "Export .mrpack"),
                            egui::vec2(200.0, 32.0),
                        )
                        .clicked()
                        {
                            app.trigger_export_modpack(vid.clone());
                        }
                        if secondary_button(
                            ui,
                            true,
                            i18n::tr("打开 modpacks 目录", "Open modpacks/"),
                        )
                        .clicked()
                        {
                            app.open_directory(&app.config.modpacks_dir());
                        }
                    });
                }
            });

            ui.add_space(8.0);
            sub_card_frame(ui, false, |ui| {
                ui.set_width(ui.available_width());
                ui.label(
                    RichText::new(i18n::tr("快捷子目录入口", "Quick Folders"))
                        .size(theme::FONT_SECTION)
                        .strong()
                        .color(p.text_primary),
                );
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    for (sub, label) in [
                        ("saves", i18n::tr("世界存档 (saves)", "Worlds (saves)")),
                        ("shaderpacks", i18n::tr("光影包 (shaderpacks)", "Shaders")),
                        ("resourcepacks", i18n::tr("资源包 (resourcepacks)", "Resource Packs")),
                        ("schematics", i18n::tr("投影 (schematics)", "Schematics")),
                        ("screenshots", i18n::tr("截图 (screenshots)", "Screenshots")),
                        ("config", i18n::tr("配置 (config)", "Configs")),
                        ("logs", i18n::tr("日志 (logs)", "Logs")),
                    ] {
                        if secondary_button(ui, true, label).clicked() {
                            app.open_directory(&run_dir.join(sub));
                        }
                    }
                });
            });

            ui.add_space(8.0);
            sub_card_frame(ui, false, |ui| {
                ui.set_width(ui.available_width());
                ui.label(
                    RichText::new(i18n::tr("日志与排错清理", "Log Cleanup"))
                        .size(theme::FONT_SECTION)
                        .strong()
                        .color(p.text_primary),
                );
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    if secondary_button(ui, true, i18n::tr("打开 latest.log", "Open latest.log"))
                        .clicked()
                    {
                        app.open_file_in_os(&run_dir.join("logs").join("latest.log"));
                    }
                    if secondary_button(
                        ui,
                        true,
                        i18n::tr("清理旧日志与崩溃报告", "Clear Old Logs"),
                    )
                    .clicked()
                    {
                        match clear_old_logs(&run_dir) {
                            Ok(n) => app.show_toast(
                                false,
                                format!("{} {n}", i18n::tr("已清理历史日志文件数：", "Removed log files:")),
                            ),
                            Err(e) => app.show_toast(
                                true,
                                format!("{}: {e}", i18n::tr("清理失败", "Cleanup failed")),
                            ),
                        }
                    }
                });
            });
        });
}

/// 实例内 Litematica 投影原理图管理标签页
fn render_schematics_tab(app: &mut LauncherApp, ui: &mut egui::Ui) {
    let p = theme::current();
    let schem_dir = app
        .config
        .schematics_dir_for(app.config.selected_version.as_deref());

    path_row_with_actions(
        ui,
        i18n::tr("目录：", "Dir: "),
        &schem_dir.display().to_string(),
        |ui| {
            if ui.small_button(i18n::tr("打开目录", "Open")).clicked() {
                let _ = std::fs::create_dir_all(&schem_dir);
                app.open_directory(&schem_dir);
            }
            if ui.small_button(i18n::tr("刷新", "Refresh")).clicked() {
                app.trigger_refresh_local_schematics();
            }
            if ui.small_button(i18n::tr("+ 导入投影", "+ Import")).clicked() {
                app.trigger_pick_schematic_file();
            }
            if ui
                .small_button(i18n::tr("一键装 Litematica", "Install Litematica"))
                .clicked()
            {
                app.trigger_install_litematica_mods();
            }
            if ui.small_button(i18n::tr("下载更多投影", "Browse Online")).clicked() {
                let ctx = ui.ctx().clone();
                app.content_kind = ContentKind::Schematic;
                app.mod_target_version = app.config.selected_version.clone();
                app.switch_page(&ctx, Page::DownloadMods);
                if app.schematic_results.is_empty() {
                    app.trigger_search_schematics_page(0);
                }
            }
        },
    );
    ui.add_space(6.0);

    if app.local_schematics.is_empty() {
        ui.label(
            RichText::new(i18n::tr(
                "当前实例 schematics/ 目录为空。可点击上方「导入投影」或前往「内容下载中心 → 投影原理图」在线下载。",
                "No schematics found. Import a local file or browse MineMev under Downloads -> Schematics.",
            ))
            .size(theme::FONT_BODY)
            .color(p.text_muted),
        );
        return;
    }

    let mut ask_delete = None;
    let mut cancel_delete = false;
    let mut do_delete = None;
    let mut start_rename = None;
    let mut commit_rename: Option<(std::path::PathBuf, String)> = None;
    let mut cancel_rename = false;

    let scroll_h = (ui.available_height() - 8.0).max(160.0);
    let list = app.local_schematics.clone();
    egui::ScrollArea::vertical()
        .id_salt("local_schematics_scroll")
        .max_height(scroll_h)
        .show(ui, |ui| {
            for s in &list {
                sub_card_frame(ui, false, |ui| {
                    ui.set_width(ui.available_width());
                    row_right_first(
                        ui,
                        |ui| {
                            pill_badge(ui, &s.format, p.accent, p.accent_soft);
                            ui.label(
                                RichText::new(format_bytes(s.size_bytes))
                                    .size(theme::FONT_BADGE)
                                    .color(p.text_muted),
                            );
                        },
                        |ui| {
                            let display_title = match &s.title {
                                Some(t) if t != &s.file_name => format!("{t} ({})", s.rel_path),
                                _ => s.rel_path.clone(),
                            };
                            truncated_label(
                                ui,
                                &display_title,
                                theme::FONT_BODY,
                                p.text_primary,
                                true,
                            );
                        },
                    );

                    let mut meta_parts = Vec::new();
                    if let Some(a) = &s.author {
                        meta_parts.push(format!("{}: {a}", i18n::tr("作者", "Author")));
                    }
                    if let Some((x, y, z)) = s.dimensions {
                        meta_parts.push(format!("{}: {x}×{y}×{z}", i18n::tr("尺寸", "Size")));
                    }
                    if let Some(b) = s.total_blocks {
                        meta_parts.push(format!("{}: {b}", i18n::tr("方块", "Blocks")));
                    }
                    if let Some(r) = s.region_count {
                        meta_parts.push(format!("{}: {r}", i18n::tr("区域", "Regions")));
                    }
                    if !meta_parts.is_empty() {
                        ui.label(
                            RichText::new(meta_parts.join("  ·  "))
                                .size(theme::FONT_CAPTION)
                                .color(p.text_secondary),
                        );
                    }

                    ui.add_space(4.0);
                    let is_renaming = app
                        .renaming_schematic
                        .as_ref()
                        .is_some_and(|(p, _)| p == &s.path);
                    if is_renaming {
                        if let Some((_, buf)) = app.renaming_schematic.as_mut() {
                            ui.horizontal(|ui| {
                                ui.add(
                                    egui::TextEdit::singleline(buf)
                                        .desired_width(190.0)
                                        .font(egui::FontId::proportional(theme::FONT_CAPTION)),
                                );
                                if ui.small_button(i18n::tr("保存", "Save")).clicked() {
                                    commit_rename = Some((s.path.clone(), buf.clone()));
                                }
                                if ui.small_button(i18n::tr("取消", "Cancel")).clicked() {
                                    cancel_rename = true;
                                }
                            });
                        }
                    } else {
                        row_right_first(
                            ui,
                            |ui| {
                                if app.confirm_delete_schematic.as_ref() == Some(&s.path) {
                                    if ui
                                        .small_button(
                                            RichText::new(i18n::tr("确认删", "Confirm"))
                                                .color(p.danger),
                                        )
                                        .clicked()
                                    {
                                        do_delete = Some(s.path.clone());
                                    }
                                    if ui.small_button(i18n::tr("取消", "Cancel")).clicked() {
                                        cancel_delete = true;
                                    }
                                } else if ui.small_button(i18n::tr("删除", "Delete")).clicked() {
                                    ask_delete = Some(s.path.clone());
                                }
                                if ui.small_button(i18n::tr("重命名", "Rename")).clicked() {
                                    let stem = s
                                        .path
                                        .file_stem()
                                        .and_then(|x| x.to_str())
                                        .unwrap_or(&s.file_name)
                                        .to_string();
                                    start_rename = Some((s.path.clone(), stem));
                                }
                            },
                            |ui| {
                                ui.label(
                                    RichText::new(&s.file_name)
                                        .size(theme::FONT_BADGE)
                                        .color(p.text_muted),
                                );
                            },
                        );
                    }
                });
                ui.add_space(5.0);
            }
        });

    if let Some(p) = ask_delete {
        app.confirm_delete_schematic = Some(p);
    }
    if cancel_delete {
        app.confirm_delete_schematic = None;
    }
    if let Some(p) = do_delete {
        app.confirm_delete_schematic = None;
        match delete_schematic_file(&p) {
            Ok(()) => {
                app.trigger_refresh_local_schematics();
                app.show_toast(false, i18n::tr("已删除投影文件", "Schematic deleted"));
            }
            Err(e) => app.show_toast(
                true,
                format!("{}: {e}", i18n::tr("删除失败", "Delete failed")),
            ),
        }
    }
    if let Some(pair) = start_rename {
        app.renaming_schematic = Some(pair);
    }
    if cancel_rename {
        app.renaming_schematic = None;
    }
    if let Some((path, new_stem)) = commit_rename {
        match rename_schematic_file(&path, &new_stem) {
            Ok(_) => {
                app.renaming_schematic = None;
                app.trigger_refresh_local_schematics();
                app.show_toast(false, i18n::tr("投影已重命名", "Schematic renamed"));
            }
            Err(e) => app.show_toast(
                true,
                format!("{}: {e}", i18n::tr("重命名失败", "Rename failed")),
            ),
        }
    }
}
