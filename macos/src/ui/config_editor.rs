use egui::{RichText, Rounding, Stroke};
use std::collections::BTreeMap;

use crate::app::{LauncherApp, Page};
use crate::core::game_config::{
    has_config_backup, lookup_schema, restore_config_backup, save_config_file,
    ConfigFileInfo, ConfigTranslateCache, ConfigValue, SchemaWidget,
};
use crate::ui::{
    i18n, pill_badge, primary_button, row_right_first, search_text_edit, secondary_button,
    sub_card_frame, theme, truncated_label, two_column_split_with,
};

/// 实例内可视化游戏配置编辑器（支持原版 options.txt 与模组 .json/.json5/.toml/.properties/.cfg）
pub fn render_config_editor(app: &mut LauncherApp, ui: &mut egui::Ui) {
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

    let has_cfg = app.active_config.is_some();
    let is_dirty = app.active_config.as_ref().is_some_and(|c| c.dirty);
    let active_path = app.active_config.as_ref().map(|c| c.info.path.clone());
    let has_bak = active_path.as_deref().is_some_and(has_config_backup);
    let has_ds_key = !app.effective_deepseek_api_key().is_empty();
    let title_str = app
        .active_config
        .as_ref()
        .map(|c| {
            if c.dirty {
                format!("{} *", c.info.rel_path)
            } else {
                c.info.rel_path.clone()
            }
        })
        .unwrap_or_else(|| {
            i18n::tr("可视化配置编辑（原版与模组）", "Visual Config Editor (Vanilla & Mods)")
                .to_string()
        });

    let mut do_save = false;
    let mut do_restore = false;
    let mut do_translate = false;
    let mut do_ai_tune = false;
    let mut go_settings = false;

    truncated_label(
        ui,
        &title_str,
        theme::FONT_BODY,
        if is_dirty { p.warning } else { p.text_primary },
        true,
    );
    ui.add_space(3.0);
    ui.horizontal_wrapped(|ui| {
        if primary_button(
            ui,
            is_dirty,
            i18n::tr("保存修改", "Save"),
            egui::vec2(84.0, 26.0),
        )
        .clicked()
        {
            do_save = true;
        }
        if secondary_button(ui, has_bak, i18n::tr("还原备份", "Restore .bak")).clicked() {
            do_restore = true;
        }
        if !has_ds_key {
            if secondary_button(ui, true, i18n::tr("去设置填 DeepSeek Key", "Set DeepSeek Key"))
                .clicked()
            {
                go_settings = true;
            }
        } else {
            if secondary_button(
                ui,
                !app.ai_config_tuning,
                if app.ai_config_tuning {
                    i18n::tr("AI 调参中...", "AI Tuning...")
                } else {
                    i18n::tr("AI 平衡调参", "AI Balance Tune")
                },
            )
            .clicked()
            {
                do_ai_tune = true;
            }
            if secondary_button(
                ui,
                has_cfg && !app.config_translating,
                if app.config_translating {
                    i18n::tr("AI 翻译中...", "Translating...")
                } else {
                    i18n::tr("AI 翻译未收录项", "AI Translate Keys")
                },
            )
            .clicked()
            {
                do_translate = true;
            }
        }
        if ui.small_button(i18n::tr("刷新", "Refresh")).clicked() {
            app.refresh_instance_configs();
        }
        if ui.small_button(i18n::tr("打开 config", "Open config/")).clicked() {
            app.open_directory(&run_dir.join("config"));
        }
    });

    if go_settings {
        let ctx = ui.ctx().clone();
        app.switch_page(&ctx, Page::Settings);
        return;
    }
    if do_translate {
        app.trigger_translate_active_config();
    }
    if do_ai_tune {
        app.trigger_ai_tune_instance_configs(vid.clone(), String::new());
    }
    if do_save {
        let save_res = app.active_config.as_mut().map(|cfg| {
            save_config_file(cfg).map(|()| {
                cfg.dirty = false;
                cfg.info.rel_path.clone()
            })
        });
        match save_res {
            Some(Ok(rel)) => {
                app.show_toast(
                    false,
                    format!(
                        "{} {rel} ({})",
                        i18n::tr("已保存", "Saved"),
                        i18n::tr("已备份 .bak", ".bak backup created")
                    ),
                );
            }
            Some(Err(e)) => {
                app.show_toast(true, format!("{}: {e}", i18n::tr("保存配置失败", "Save failed")))
            }
            None => {}
        }
    }
    if do_restore {
        if let Some(info) = app.active_config.as_ref().map(|c| c.info.clone()) {
            match restore_config_backup(&info.path) {
                Ok(()) => {
                    app.open_instance_config(&info);
                    app.show_toast(
                        false,
                        format!("{} {}", i18n::tr("已从备份还原", "Restored from .bak:"), info.rel_path),
                    );
                }
                Err(e) => {
                    app.show_toast(true, format!("{}: {e}", i18n::tr("还原失败", "Restore failed")))
                }
            }
        }
    }

    ui.add_space(4.0);
    ui.horizontal_wrapped(|ui| {
        ui.label(
            RichText::new(i18n::tr("筛选配置项：", "Filter:"))
                .size(theme::FONT_CAPTION)
                .color(p.text_secondary),
        );
        let search_w = (ui.available_width() * 0.45).clamp(140.0, 280.0);
        search_text_edit(
            ui,
            &mut app.config_search,
            i18n::tr("搜索键名 / 中文名 / 说明...", "Search key / label / note..."),
            search_w,
        );
        ui.checkbox(
            &mut app.config_only_untranslated,
            i18n::tr("仅看未翻译项", "Untranslated only"),
        );
    });
    ui.add_space(4.0);

    if app.config_files.is_empty() {
        ui.add(
            egui::Label::new(
                RichText::new(i18n::tr(
                    "当前实例尚未生成 options.txt 或 config/ 配置文件；请先启动一次游戏后再刷新查看。",
                    "No options.txt or config/ files yet. Launch the game once and refresh.",
                ))
                .size(theme::FONT_BODY)
                .color(p.text_muted),
            )
            .wrap(),
        );
        return;
    }

    two_column_split_with(
        ui,
        app,
        0.31,
        10.0,
        |ui, app| render_config_file_list(app, ui),
        |ui, app| render_config_form(app, ui),
    );
}

fn render_config_file_list(app: &mut LauncherApp, ui: &mut egui::Ui) {
    let p = theme::current();
    let active_path = app.active_config.as_ref().map(|c| c.info.path.clone());
    let mut picked: Option<ConfigFileInfo> = None;

    let scroll_h = (ui.available_height() - 8.0).max(160.0);
    egui::ScrollArea::vertical()
        .id_salt("config_file_list_scroll")
        .max_height(scroll_h)
        .show(ui, |ui| {
            for (idx, info) in app.config_files.iter().enumerate() {
                let selected = active_path.as_ref() == Some(&info.path);
                let frame_resp = egui::Frame::none()
                    .fill(if selected {
                        p.accent_soft
                    } else {
                        p.surface_elevated
                    })
                    .stroke(Stroke::new(
                        1.0_f32,
                        if selected { p.border_active } else { p.border },
                    ))
                    .rounding(Rounding::same(8.0))
                    .inner_margin(egui::Margin::symmetric(8.0, 6.0))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        row_right_first(
                            ui,
                            |ui| {
                                pill_badge(
                                    ui,
                                    if info.is_vanilla {
                                        i18n::tr("原版", "Vanilla")
                                    } else {
                                        info.format.display_tag()
                                    },
                                    if info.is_vanilla {
                                        p.accent
                                    } else {
                                        p.accent_blue
                                    },
                                    if info.is_vanilla {
                                        p.accent_soft
                                    } else {
                                        theme::mix_color(p.surface, p.accent_blue, 0.16)
                                    },
                                );
                            },
                            |ui| {
                                truncated_label(
                                    ui,
                                    &info.file_name,
                                    theme::FONT_BODY,
                                    p.text_primary,
                                    selected,
                                );
                            },
                        );
                        if !info.is_vanilla {
                            truncated_label(
                                ui,
                                &info.rel_path,
                                theme::FONT_BADGE,
                                p.text_muted,
                                false,
                            );
                        }
                    });

                let row_id = ui.make_persistent_id(("cfg_file_row", idx));
                let click_resp = ui
                    .interact(frame_resp.response.rect, row_id, egui::Sense::click())
                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                if click_resp.hovered() && !selected {
                    ui.painter().rect_stroke(
                        frame_resp.response.rect,
                        Rounding::same(8.0),
                        Stroke::new(1.0_f32, p.accent.gamma_multiply(0.6)),
                    );
                }
                if click_resp.clicked() {
                    picked = Some(info.clone());
                }
                ui.add_space(4.0);
            }
        });

    if let Some(info) = picked {
        app.open_instance_config(&info);
    }
}

fn render_config_form(app: &mut LauncherApp, ui: &mut egui::Ui) {
    let p = theme::current();
    let Some(cfg_snapshot) = app.active_config.as_ref() else {
        ui.label(
            RichText::new(i18n::tr(
                "请在左侧选择一个配置文件查看可编辑项目。",
                "Select a config file on the left to edit.",
            ))
            .size(theme::FONT_BODY)
            .color(p.text_muted),
        );
        return;
    };

    if cfg_snapshot.entries.is_empty() {
        ui.add(
            egui::Label::new(
                RichText::new(i18n::tr(
                    "该配置文件仅包含复杂数组或暂未检测到标量键值；可点击“打开 config”手动查看。",
                    "No scalar keys detected in this file. Open config/ to inspect manually.",
                ))
                .size(theme::FONT_BODY)
                .color(p.text_muted),
            )
            .wrap(),
        );
        return;
    }

    let file_name = cfg_snapshot.info.file_name.clone();
    let file_stem = cfg_snapshot.info.file_stem.clone();
    let filter_lower = app.config_search.trim().to_lowercase();
    let only_untranslated = app.config_only_untranslated;

    // 按分组索引收集满足条件的条目索引与展示元数据
    let mut groups: BTreeMap<String, Vec<(usize, String, String, SchemaWidget)>> = BTreeMap::new();
    for (idx, entry) in cfg_snapshot.entries.iter().enumerate() {
        let schema = lookup_schema(&file_name, &entry.full_key);
        let cache_k = ConfigTranslateCache::make_key(&file_stem, &entry.full_key);
        let ai_trans = app.config_translations.get(&cache_k);

        let is_translated = schema.is_some() || ai_trans.is_some();
        if only_untranslated && is_translated {
            continue;
        }

        let (group, label, desc, widget) = if let Some(h) = schema {
            (
                h.group.to_string(),
                h.label.to_string(),
                h.desc.to_string(),
                h.widget,
            )
        } else if let Some(t) = ai_trans {
            let g = if entry.section.is_empty() {
                i18n::tr("常规设置", "General").to_string()
            } else {
                entry.section.clone()
            };
            let d = if t.desc.is_empty() {
                entry.comment.clone().unwrap_or_default()
            } else {
                t.desc.clone()
            };
            (g, t.label.clone(), d, SchemaWidget::Default)
        } else {
            let g = if entry.section.is_empty() {
                i18n::tr("常规设置", "General").to_string()
            } else {
                entry.section.clone()
            };
            (
                g,
                entry.key.clone(),
                entry.comment.clone().unwrap_or_default(),
                SchemaWidget::Default,
            )
        };

        if !filter_lower.is_empty() {
            let hay = format!("{} {} {} {}", entry.full_key, label, desc, group).to_lowercase();
            if !hay.contains(&filter_lower) {
                continue;
            }
        }

        groups
            .entry(group)
            .or_default()
            .push((idx, label, desc, widget));
    }

    if groups.is_empty() {
        ui.label(
            RichText::new(i18n::tr(
                "没有匹配当前筛选条件的配置项。",
                "No entries match the current filter.",
            ))
            .size(theme::FONT_BODY)
            .color(p.text_muted),
        );
        return;
    }

    let Some(cfg) = app.active_config.as_mut() else {
        return;
    };

    let scroll_h = (ui.available_height() - 8.0).max(160.0);
    egui::ScrollArea::vertical()
        .id_salt(("cfg_form_scroll", &cfg.info.rel_path))
        .max_height(scroll_h)
        .show(ui, |ui| {
            for (group_name, items) in groups {
                ui.label(
                    RichText::new(format!("{group_name} ({})", items.len()))
                        .size(theme::FONT_SECTION)
                        .strong()
                        .color(p.accent),
                );
                ui.add_space(4.0);

                for (entry_idx, label, desc, widget) in items {
                    let entry = &mut cfg.entries[entry_idx];
                    let mut changed = false;

                    sub_card_frame(ui, false, |ui| {
                        ui.set_width(ui.available_width());
                        row_right_first(
                            ui,
                            |ui| {
                                render_value_control(
                                    ui,
                                    entry_idx,
                                    &mut entry.value,
                                    widget,
                                    &mut changed,
                                );
                            },
                            |ui| {
                                ui.vertical(|ui| {
                                    truncated_label(
                                        ui,
                                        &label,
                                        theme::FONT_BODY,
                                        p.text_primary,
                                        true,
                                    );
                                    if label != entry.full_key {
                                        truncated_label(
                                            ui,
                                            &entry.full_key,
                                            theme::FONT_BADGE,
                                            p.text_muted,
                                            false,
                                        );
                                    }
                                });
                            },
                        );

                        if !desc.trim().is_empty() {
                            ui.add(
                                egui::Label::new(
                                    RichText::new(&desc)
                                        .size(theme::FONT_CAPTION)
                                        .color(p.text_secondary),
                                )
                                .wrap(),
                            );
                        }
                    });
                    ui.add_space(4.0);

                    if changed {
                        cfg.dirty = true;
                    }
                }
                ui.add_space(6.0);
            }
        });
}

fn render_value_control(
    ui: &mut egui::Ui,
    salt: usize,
    value: &mut ConfigValue,
    widget: SchemaWidget,
    changed: &mut bool,
) {
    if let SchemaWidget::Enum(opts) = widget {
        let cur_raw = value.to_plain_string();
        let cur_lbl = opts
            .iter()
            .find(|(raw, _)| *raw == cur_raw)
            .map(|(_, lbl)| *lbl)
            .unwrap_or(&cur_raw);
        let mut picked: Option<&'static str> = None;
        egui::ComboBox::from_id_salt(("cfg_enum", salt))
            .width(140.0)
            .selected_text(cur_lbl)
            .show_ui(ui, |ui| {
                for &(raw, lbl) in opts {
                    if ui.selectable_label(cur_raw == raw, lbl).clicked() && cur_raw != raw {
                        picked = Some(raw);
                    }
                }
            });
        if let Some(new_raw) = picked {
            *value = match value {
                ConfigValue::Bool(_) => ConfigValue::Bool(new_raw == "true"),
                ConfigValue::Int(_) => new_raw
                    .parse::<i64>()
                    .map(ConfigValue::Int)
                    .unwrap_or_else(|_| ConfigValue::Text(new_raw.to_string())),
                ConfigValue::Float(_) => new_raw
                    .parse::<f64>()
                    .map(ConfigValue::Float)
                    .unwrap_or_else(|_| ConfigValue::Text(new_raw.to_string())),
                ConfigValue::Text(_) => ConfigValue::Text(new_raw.to_string()),
            };
            *changed = true;
        }
        return;
    }

    match value {
        ConfigValue::Bool(b) => {
            if ui
                .checkbox(
                    b,
                    if *b {
                        i18n::tr("开启", "On")
                    } else {
                        i18n::tr("关闭", "Off")
                    },
                )
                .changed()
            {
                *changed = true;
            }
        }
        ConfigValue::Int(i) => match widget {
            SchemaWidget::IntSlider(min_v, max_v) => {
                if ui.add(egui::Slider::new(i, min_v..=max_v)).changed() {
                    *changed = true;
                }
            }
            _ => {
                if ui.add(egui::DragValue::new(i)).changed() {
                    *changed = true;
                }
            }
        },
        ConfigValue::Float(f) => match widget {
            SchemaWidget::FloatSlider(min_v, max_v) => {
                if ui.add(egui::Slider::new(f, min_v..=max_v)).changed() {
                    *changed = true;
                }
            }
            _ => {
                if ui.add(egui::DragValue::new(f).speed(0.05)).changed() {
                    *changed = true;
                }
            }
        },
        ConfigValue::Text(s) => {
            let w = (ui.available_width() * 0.4).clamp(110.0, 210.0);
            if ui
                .add(egui::TextEdit::singleline(s).desired_width(w))
                .changed()
            {
                *changed = true;
            }
        }
    }
}
