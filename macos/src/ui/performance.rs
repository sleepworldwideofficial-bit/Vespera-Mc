use egui::RichText;

use crate::app::{LauncherApp, Page};
use crate::core::hardware::HardwareOptMode;
use crate::core::perf::{
    apply_fps_options, build_hardware_jvm_args, build_perf_jvm_args, has_options_backup,
    recommended_memory_mb, recommended_perf_mods, restore_fps_options, switch_windows_power_plan,
    HardwareJvmTuning, OptionsPerfLevel, PerformancePreset,
};
use crate::model::loader::LoaderKind;
use crate::ui::{
    card_frame, i18n, loader_badge, page_header_with_actions, path_row_with_actions, pill_badge,
    primary_button, row_right_first, row_right_first_with, secondary_button, sub_card_frame,
    theme, truncated_label,
};

/// MC 游戏激进性能优化中心页面
pub fn render_performance(app: &mut LauncherApp, ui: &mut egui::Ui) {
    let p = theme::current();

        page_header_with_actions(
            ui,
            i18n::tr("性能优化中心", "Performance Center"),
            i18n::tr(
                "支持 Windows / Intel / AMD 专项优化、Aikar G1GC / ZGC、进程高优先级、电源计划与多线程优化 Mod",
                "Dedicated Windows / Intel / AMD tuning, Aikar G1GC / ZGC, process priority, power plans & FPS mods",
            ),
            |ui| {
            if secondary_button(
                ui,
                !app.speed_probing,
                if app.speed_probing {
                    i18n::tr("正在测速...", "Probing...")
                } else {
                    i18n::tr("重新测速下载源", "Re-probe Mirrors")
                },
            )
            .clicked()
            {
                app.trigger_probe_speed();
                app.trigger_probe_mc_source();
            }
        },
    );

    egui::ScrollArea::vertical().show(ui, |ui| {
        // 1. 本机硬件 & 目标版本概览条
        card_frame(ui, |ui| {
            ui.set_width(ui.available_width());
            let (rec_min, rec_max) = recommended_memory_mb(app.system_memory_mb);
            row_right_first_with(
                ui,
                app,
                |ui, app| {
                    let cur_ver = app
                        .mod_target_version
                        .clone()
                        .or_else(|| app.config.selected_version.clone())
                        .unwrap_or_else(|| i18n::tr("未选择版本", "No version").to_string());
                    let mut picked = None;
                    egui::ComboBox::from_id_salt("perf_target_ver_combo")
                        .width(220.0)
                        .selected_text(cur_ver)
                        .show_ui(ui, |ui| {
                            for v in &app.installed_versions {
                                let sel = app.mod_target_version.as_deref() == Some(v.id.as_str());
                                if ui
                                    .selectable_label(
                                        sel,
                                        format!("{} [{}]", v.id, v.loader_kind.display_name()),
                                    )
                                    .clicked()
                                {
                                    picked = Some(v.id.clone());
                                }
                            }
                        });
                    if let Some(vid) = picked {
                        app.mod_target_version = Some(vid.clone());
                        app.sync_mod_filters_from_version(&vid);
                    }
                    ui.label(
                        RichText::new(i18n::tr("优化目标实例：", "Target Instance:"))
                            .size(theme::FONT_BODY)
                            .color(p.text_secondary),
                    );
                },
                |ui, app| {
                    ui.horizontal_wrapped(|ui| {
                        pill_badge(
                            ui,
                            &format!(
                                "{}: {} MB",
                                i18n::tr("本机物理内存", "System RAM"),
                                app.system_memory_mb
                            ),
                            p.accent_blue,
                            theme::mix_color(p.surface, p.accent_blue, 0.16),
                        );
                        pill_badge(
                            ui,
                            &format!(
                                "{}: {rec_min} - {rec_max} MB",
                                i18n::tr("推荐分配", "Recommended")
                            ),
                            p.accent,
                            p.accent_soft,
                        );
                    });
                },
            );
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                pill_badge(
                    ui,
                    &format!(
                        "CPU: {} ({}C/{}T)",
                        app.hardware.cpu_name,
                        app.hardware.physical_cores,
                        app.hardware.logical_cores
                    ),
                    p.text_primary,
                    p.surface_elevated,
                );
                pill_badge(
                    ui,
                    &format!("GPU: {}", app.hardware.gpu_name),
                    p.text_secondary,
                    p.surface_elevated,
                );
                if app.hardware.is_intel_hybrid {
                    pill_badge(
                        ui,
                        i18n::tr("Intel 大小核", "Intel Hybrid P/E"),
                        p.accent_blue,
                        theme::mix_color(p.surface, p.accent_blue, 0.16),
                    );
                }
                if app.hardware.is_amd_x3d {
                    pill_badge(
                        ui,
                        "AMD X3D V-Cache",
                        p.warning,
                        theme::mix_color(p.surface, p.warning, 0.18),
                    );
                }
                if app.hardware.is_amd_multi_ccd {
                    pill_badge(
                        ui,
                        i18n::tr("AMD 多 CCD", "AMD Multi-CCD"),
                        p.warning,
                        theme::mix_color(p.surface, p.warning, 0.18),
                    );
                }
            });
        });

        ui.add_space(12.0);

        // 1.5 Windows 与 Intel / AMD 硬件专项优化卡片
        card_frame(ui, |ui| {
            ui.set_width(ui.available_width());
            row_right_first(
                ui,
                |ui| {
                    pill_badge(
                        ui,
                        &format!(
                            "{} / {}",
                            app.hardware.cpu_vendor.label(),
                            app.hardware.gpu_vendor.label()
                        ),
                        p.accent,
                        p.accent_soft,
                    );
                },
                |ui| {
                    truncated_label(
                        ui,
                        i18n::tr(
                            "Windows 与 Intel / AMD 硬件专项优化",
                            "Windows & Intel / AMD Hardware Tuning",
                        ),
                        theme::FONT_SECTION,
                        p.text_primary,
                        true,
                    );
                },
            );
            ui.add_space(6.0);

            let mut hw_changed = false;
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new(i18n::tr("优化模式：", "Profile:"))
                        .size(theme::FONT_BODY)
                        .color(p.text_secondary),
                );
                for mode in [
                    HardwareOptMode::Auto,
                    HardwareOptMode::Intel,
                    HardwareOptMode::Amd,
                    HardwareOptMode::Generic,
                ] {
                    if ui
                        .selectable_label(app.config.hw_opt_mode == mode, mode.display_name())
                        .clicked()
                        && app.config.hw_opt_mode != mode
                    {
                        app.config.hw_opt_mode = mode;
                        hw_changed = true;
                    }
                }
            });
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                if ui
                    .checkbox(
                        &mut app.config.intel_hybrid_opt,
                        i18n::tr(
                            "Intel 大小核与指令集优化（AES / FMA / VectorCmov · GC 线程防 E-Core 抖动）",
                            "Intel Hybrid P/E & ISA Tuning (AES/FMA/VectorCmov · GC thread cap)",
                        ),
                    )
                    .changed()
                {
                    hw_changed = true;
                }
                if ui
                    .checkbox(
                        &mut app.config.amd_opengl_opt,
                        i18n::tr(
                            "AMD 多 CCD NUMA & Radeon OpenGL 防卡顿优化",
                            "AMD Multi-CCD NUMA & Radeon OpenGL Tuning",
                        ),
                    )
                    .changed()
                {
                    hw_changed = true;
                }
                if ui
                    .checkbox(
                        &mut app.config.win_high_priority,
                        i18n::tr(
                            "Windows 启动后自动提升游戏进程优先级 (High)",
                            "Windows High Process Priority for javaw.exe",
                        ),
                    )
                    .changed()
                {
                    hw_changed = true;
                }
            });
            if hw_changed {
                app.save_config();
            }

            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                if secondary_button(
                    ui,
                    cfg!(target_os = "windows"),
                    i18n::tr("切换 Windows 高性能电源计划", "High Performance Power Plan"),
                )
                .clicked()
                {
                    match switch_windows_power_plan(true) {
                        Ok(msg) => app.show_toast(false, msg),
                        Err(e) => app.show_toast(true, e.to_string()),
                    }
                }
                if secondary_button(
                    ui,
                    cfg!(target_os = "windows"),
                    i18n::tr("恢复平衡电源计划", "Balanced Power Plan"),
                )
                .clicked()
                {
                    match switch_windows_power_plan(false) {
                        Ok(msg) => app.show_toast(false, msg),
                        Err(e) => app.show_toast(true, e.to_string()),
                    }
                }
                if !cfg!(target_os = "windows") {
                    ui.label(
                        RichText::new(i18n::tr(
                            "（当前在 macOS 运行，电源计划与进程优先级按钮将在 Windows 版自动激活）",
                            "(Power plan & process priority activate automatically on Windows)",
                        ))
                        .size(theme::FONT_BADGE)
                        .color(p.text_muted),
                    );
                }
            });

            let (hw_args, hw_envs) = build_hardware_jvm_args(
                &HardwareJvmTuning {
                    mode: app.config.hw_opt_mode,
                    hardware: app.hardware.clone(),
                    intel_hybrid_opt: app.config.intel_hybrid_opt,
                    amd_opengl_opt: app.config.amd_opengl_opt,
                },
                21,
                true,
            );
            let env_preview = if hw_envs.is_empty() {
                String::new()
            } else {
                format!(
                    " | ENV: {}",
                    hw_envs
                        .iter()
                        .map(|(k, v)| format!("{k}={v}"))
                        .collect::<Vec<_>>()
                        .join(" ")
                )
            };
            ui.add_space(4.0);
            ui.add(
                egui::Label::new(
                    RichText::new(format!(
                        "{}: {}{env_preview}",
                        i18n::tr("Windows 硬件优化参数预览", "Windows HW Flags Preview"),
                        hw_args.join(" ")
                    ))
                    .monospace()
                    .size(theme::FONT_BADGE)
                    .color(p.text_muted),
                )
                .wrap(),
            );
        });

        ui.add_space(12.0);

        // 2. JVM GC 性能预设（5 档可选）
        card_frame(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(
                RichText::new(i18n::tr(
                    "JVM 垃圾回收 (GC) 帧率调优预设",
                    "JVM Garbage Collection (GC) Presets",
                ))
                .size(theme::FONT_SECTION)
                .strong()
                .color(p.text_primary),
            );
            ui.add(
                egui::Label::new(
                    RichText::new(i18n::tr(
                        "支持标准 / 均衡 G1 / 极致 Aikar G1 / 低延迟 ZGC / 极限压榨 ZGC，启动时自动注入",
                        "Auto-injected on launch: Standard, Balanced G1, Aikar Ultra G1, ZGC & Extreme ZGC",
                    ))
                    .size(theme::FONT_CAPTION)
                    .color(p.text_secondary),
                )
                .wrap(),
            );
            ui.add_space(8.0);

            let presets = [
                PerformancePreset::Default,
                PerformancePreset::BalancedG1,
                PerformancePreset::UltraG1,
                PerformancePreset::LowLatencyZgc,
                PerformancePreset::ExtremeZgc,
            ];
            let mut changed_preset = None;
            for chunk in presets.chunks(3) {
                ui.columns(chunk.len(), |cols| {
                    for (idx, &preset) in chunk.iter().enumerate() {
                        let selected = app.config.perf_preset == preset;
                        sub_card_frame(&mut cols[idx], selected, |ui| {
                            ui.set_width(ui.available_width());
                            ui.set_min_height(104.0);
                            truncated_label(
                                ui,
                                preset.display_name(),
                                theme::FONT_BODY,
                                if selected { p.accent } else { p.text_primary },
                                true,
                            );
                            ui.add_space(4.0);
                            ui.add(
                                egui::Label::new(
                                    RichText::new(preset.description())
                                        .size(theme::FONT_CAPTION)
                                        .color(p.text_secondary),
                                )
                                .wrap(),
                            );
                            ui.add_space(6.0);
                            if selected {
                                pill_badge(ui, i18n::tr("当前启用", "Active"), p.accent, p.accent_soft);
                            } else if ui.small_button(i18n::tr("使用此预设", "Use Preset")).clicked()
                            {
                                changed_preset = Some(preset);
                            }
                        });
                    }
                });
                ui.add_space(6.0);
            }

            if let Some(preset) = changed_preset {
                app.config.perf_preset = preset;
                app.save_config();
                app.show_toast(
                    false,
                    format!(
                        "{}: {}",
                        i18n::tr("已切换 JVM 预设", "JVM preset set to"),
                        preset.display_name()
                    ),
                );
            }

            ui.horizontal_wrapped(|ui| {
                if ui
                    .checkbox(
                        &mut app.config.aggressive_jit,
                        i18n::tr(
                            "激进 JIT 编译与大代码缓存 (ReservedCodeCacheSize=256M · 分层编译)",
                            "Aggressive JIT & 256M Code Cache",
                        ),
                    )
                    .changed()
                {
                    app.save_config();
                }
                if ui
                    .checkbox(
                        &mut app.config.prevent_sleep_throttle,
                        i18n::tr(
                            "macOS 游戏防休眠降频 (caffeinate -di)",
                            "Prevent macOS sleep throttling (caffeinate -di)",
                        ),
                    )
                    .changed()
                {
                    app.save_config();
                }
            });

            ui.add_space(4.0);
            let preview_args = build_perf_jvm_args(
                app.config.perf_preset,
                21,
                app.config.always_pre_touch,
                app.config.aggressive_jit,
                &app.config.extra_jvm_args,
            );
            let preview_text = if preview_args.is_empty() {
                i18n::tr("当前预设不附加额外 GC 参数", "No extra GC flags").to_string()
            } else {
                preview_args.join(" ")
            };
            ui.add(
                egui::Label::new(
                    RichText::new(format!(
                        "{}: {preview_text}",
                        i18n::tr("生效参数预览", "Active JVM Flags")
                    ))
                    .monospace()
                    .size(theme::FONT_CAPTION)
                    .color(p.text_muted),
                )
                .wrap(),
            );
        });

        ui.add_space(12.0);

        // 3. 内存调优与开关 + 3 档 options.txt 画质优化
        ui.columns(2, |cols| {
            card_frame(&mut cols[0], |ui| {
                ui.set_width(ui.available_width());
                ui.set_min_height(248.0);
                row_right_first(
                    ui,
                    |ui| {
                        if ui
                            .small_button(i18n::tr("一键应用推荐内存", "Apply Recommended"))
                            .clicked()
                        {
                            let (rmin, rmax) = recommended_memory_mb(app.system_memory_mb);
                            app.config.min_memory_mb = rmin;
                            app.config.max_memory_mb = rmax;
                            app.save_config();
                            app.show_toast(
                                false,
                                format!(
                                    "{}: {rmin} - {rmax} MB",
                                    i18n::tr("已设置为推荐内存", "Recommended RAM applied")
                                ),
                            );
                        }
                    },
                    |ui| {
                        truncated_label(
                            ui,
                            i18n::tr("堆内存与分配策略", "Heap Memory Tuning"),
                            theme::FONT_SECTION,
                            p.text_primary,
                            true,
                        );
                    },
                );
                ui.add_space(6.0);

                let max_cap = app.system_memory_mb.saturating_sub(1024).max(4096);
                let mut changed = false;
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(i18n::tr("最小内存 (MB)：", "Min RAM (MB):"))
                            .size(theme::FONT_BODY),
                    );
                    if ui
                        .add(
                            egui::Slider::new(&mut app.config.min_memory_mb, 256..=max_cap)
                                .step_by(256.0),
                        )
                        .changed()
                    {
                        changed = true;
                    }
                });
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(i18n::tr("最大内存 (MB)：", "Max RAM (MB):"))
                            .size(theme::FONT_BODY),
                    );
                    if ui
                        .add(
                            egui::Slider::new(&mut app.config.max_memory_mb, 512..=max_cap)
                                .step_by(256.0),
                        )
                        .changed()
                    {
                        changed = true;
                    }
                });
                if app.config.max_memory_mb < app.config.min_memory_mb {
                    app.config.max_memory_mb = app.config.min_memory_mb;
                }

                let swap_threshold = app.system_memory_mb * 65 / 100;
                if app.config.max_memory_mb > swap_threshold {
                    ui.add(
                        egui::Label::new(
                            RichText::new(format!(
                                "⚠ {}: >{swap_threshold} MB",
                                i18n::tr(
                                    "超过本机内存 65% 可能触发 Swap 降帧",
                                    "Exceeding 65% system RAM may cause swap stutter"
                                )
                            ))
                            .size(theme::FONT_CAPTION)
                            .color(p.warning),
                        )
                        .wrap(),
                    );
                }

                ui.add_space(6.0);
                if ui
                    .checkbox(
                        &mut app.config.lock_heap_memory,
                        i18n::tr(
                            "锁定堆内存 (-Xms == -Xmx，减少动态扩堆卡顿)",
                            "Lock heap (-Xms == -Xmx, avoids resize stutter)",
                        ),
                    )
                    .changed()
                {
                    changed = true;
                }
                if ui
                    .checkbox(
                        &mut app.config.always_pre_touch,
                        i18n::tr(
                            "启动时预热内存页 (-XX:+AlwaysPreTouch)",
                            "Pre-touch pages at launch (-XX:+AlwaysPreTouch)",
                        ),
                    )
                    .changed()
                {
                    changed = true;
                }
                if changed {
                    app.save_config();
                }
            });

            card_frame(&mut cols[1], |ui| {
                ui.set_width(ui.available_width());
                ui.set_min_height(248.0);
                ui.label(
                    RichText::new(i18n::tr(
                        "游戏内画质极限优化 (options.txt)",
                        "In-Game Graphics Presets (options.txt)",
                    ))
                    .size(theme::FONT_SECTION)
                    .strong()
                    .color(p.text_primary),
                );
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    for lv in [
                        OptionsPerfLevel::Balanced,
                        OptionsPerfLevel::HighFps,
                        OptionsPerfLevel::PotatoUltra,
                    ] {
                        ui.radio_value(&mut app.options_perf_level, lv, lv.display_name());
                    }
                });
                ui.add(
                    egui::Label::new(
                        RichText::new(app.options_perf_level.summary())
                            .size(theme::FONT_CAPTION)
                            .color(p.text_secondary),
                    )
                    .wrap(),
                );
                ui.add(
                    egui::Label::new(
                        RichText::new(i18n::tr(
                            "自动保留键位、语言与音量，首次修改自动备份为 options.txt.bak。",
                            "Preserves keybinds, language & volume. Creates options.txt.bak once.",
                        ))
                        .size(theme::FONT_CAPTION)
                        .color(p.text_muted),
                    )
                    .wrap(),
                );
                ui.add_space(8.0);

                let target_ver = app
                    .mod_target_version
                    .clone()
                    .or_else(|| app.config.selected_version.clone());

                if let Some(vid) = target_ver {
                    let run_dir = app.config.run_dir_for(&vid);
                    path_row_with_actions(
                        ui,
                        i18n::tr("作用目录：", "Dir: "),
                        &run_dir.display().to_string(),
                        |_| {},
                    );
                    ui.add_space(8.0);

                    let has_bak = has_options_backup(&run_dir);
                    ui.horizontal_wrapped(|ui| {
                        if primary_button(
                            ui,
                            true,
                            &format!(
                                "{} {}",
                                i18n::tr("应用", "Apply"),
                                app.options_perf_level.display_name()
                            ),
                            egui::vec2(180.0, 34.0),
                        )
                        .clicked()
                        {
                            match apply_fps_options(&run_dir, app.options_perf_level) {
                                Ok(backed_up) => {
                                    let msg = if backed_up {
                                        i18n::tr(
                                            "已备份原 options.txt 并应用高帧率配置！",
                                            "Backed up options.txt and applied FPS preset!",
                                        )
                                    } else {
                                        i18n::tr(
                                            "已应用新画质优化配置（原有备份已保留）！",
                                            "Applied graphics preset (existing backup kept)!",
                                        )
                                    };
                                    app.show_toast(false, msg);
                                }
                                Err(e) => app.show_toast(
                                    true,
                                    format!("{}: {e}", i18n::tr("优化画质失败", "Apply failed")),
                                ),
                            }
                        }

                        if secondary_button(
                            ui,
                            has_bak,
                            i18n::tr("还原原画质备份", "Restore .bak"),
                        )
                        .clicked()
                        {
                            match restore_fps_options(&run_dir) {
                                Ok(()) => app.show_toast(
                                    false,
                                    i18n::tr(
                                        "已从 options.txt.bak 还原原画质配置",
                                        "Restored options.txt from backup",
                                    ),
                                ),
                                Err(e) => app.show_toast(
                                    true,
                                    format!("{}: {e}", i18n::tr("还原失败", "Restore failed")),
                                ),
                            }
                        }
                    });
                } else {
                    ui.label(
                        RichText::new(i18n::tr(
                            "请先安装或选择一个游戏版本。",
                            "Install or select a Minecraft instance first.",
                        ))
                        .size(theme::FONT_BODY)
                        .color(p.warning),
                    );
                }
            });
        });

        ui.add_space(12.0);

        // 4. 高帧率优化模组推荐套装（极速路线探测 + 多任务并行下载）
        card_frame(ui, |ui| {
            ui.set_width(ui.available_width());
            let target_ver_id = app
                .mod_target_version
                .clone()
                .or_else(|| app.config.selected_version.clone());
            let ver_info = target_ver_id
                .as_deref()
                .and_then(|id| app.installed_versions.iter().find(|v| v.id == id))
                .cloned();

            row_right_first(
                ui,
                |ui| {
                    if let Some(info) = &ver_info {
                        loader_badge(ui, info.loader_kind);
                    }
                    if let Some(probe) = app.speed_probe {
                        let mcim_s = probe
                            .mcim_ms
                            .map(|ms| format!("{ms}ms"))
                            .unwrap_or_else(|| i18n::tr("超时", "timeout").to_string());
                        let off_s = probe
                            .official_ms
                            .map(|ms| format!("{ms}ms"))
                            .unwrap_or_else(|| i18n::tr("超时", "timeout").to_string());
                        pill_badge(
                            ui,
                            &format!(
                                "{} {} (MCIM {mcim_s} / {} {off_s})",
                                i18n::tr("优选", "Best"),
                                probe.fastest.display_name(),
                                i18n::tr("官方", "Off")
                            ),
                            p.success,
                            p.accent_soft,
                        );
                    }
                },
                |ui,| {
                    truncated_label(
                        ui,
                        i18n::tr("高帧率优化模组推荐套装", "Recommended FPS Mod Packs"),
                        theme::FONT_SECTION,
                        p.text_primary,
                        true,
                    );
                },
            );

            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new(i18n::tr(
                        "支持「核心必装」与「激进进阶」，下载时自动测速择优并在失败时切换备用源。",
                        "Includes Core and Aggressive FPS mods with auto fastest mirror & dedup.",
                    ))
                    .size(theme::FONT_CAPTION)
                    .color(p.text_secondary),
                );
                if ui
                    .checkbox(
                        &mut app.config.fastest_mod_source_auto,
                        i18n::tr("自动按最快节点下载", "Auto fastest mirror"),
                    )
                    .changed()
                {
                    app.save_config();
                }
            });
            ui.add_space(8.0);

            let Some(info) = ver_info else {
                ui.label(
                    RichText::new(i18n::tr(
                        "暂无已安装版本，请先下载带 Fabric / Forge / NeoForge 的版本。",
                        "No instance installed. Download Fabric / Forge / NeoForge first.",
                    ))
                    .size(theme::FONT_BODY)
                    .color(p.warning),
                );
                return;
            };

            if info.loader_kind == LoaderKind::Vanilla {
                row_right_first(
                    ui,
                    |ui| {
                        let ctx = ui.ctx().clone();
                        if secondary_button(ui, true, i18n::tr("去下载 Fabric 版本", "Get Fabric"))
                            .clicked()
                        {
                            app.switch_page(&ctx, Page::DownloadMc);
                        }
                    },
                    |ui| {
                        truncated_label(
                            ui,
                            i18n::tr(
                                "当前选中的是原版 Minecraft，无法加载优化 Mod。建议安装 Fabric 或 NeoForge 版本。",
                                "Vanilla cannot load optimization mods. Install Fabric or NeoForge instead.",
                            ),
                            theme::FONT_BODY,
                            p.warning,
                            false,
                        );
                    },
                );
                return;
            }

            let recs = recommended_perf_mods(Some(info.loader_kind));
            let core_mods: Vec<_> = recs.iter().filter(|m| !m.is_aggressive).cloned().collect();
            let agg_mods: Vec<_> = recs.iter().filter(|m| m.is_aggressive).cloned().collect();

            let mut single_slug = None;

            ui.label(
                RichText::new(i18n::tr("① 核心必装优化组", "1. Core Optimization Mods"))
                    .size(theme::FONT_SECTION)
                    .strong()
                    .color(p.accent),
            );
            ui.add_space(4.0);
            for m in &core_mods {
                sub_card_frame(ui, false, |ui| {
                    ui.set_width(ui.available_width());
                    row_right_first(
                        ui,
                        |ui| {
                            if secondary_button(ui, true, i18n::tr("安装", "Install")).clicked() {
                                single_slug = Some(m.slug.to_string());
                            }
                        },
                        |ui| {
                            ui.vertical(|ui| {
                                truncated_label(
                                    ui,
                                    m.name,
                                    theme::FONT_BODY,
                                    p.text_primary,
                                    true,
                                );
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(m.description)
                                            .size(theme::FONT_CAPTION)
                                            .color(p.text_secondary),
                                    )
                                    .wrap(),
                                );
                            });
                        },
                    );
                });
                ui.add_space(4.0);
            }

            if !agg_mods.is_empty() {
                ui.add_space(8.0);
                ui.label(
                    RichText::new(i18n::tr(
                        "② 激进进阶优化组（极限榨干 CPU / GPU）",
                        "2. Aggressive Mods (Max CPU/GPU Tuning)",
                    ))
                    .size(theme::FONT_SECTION)
                    .strong()
                    .color(p.warning),
                );
                ui.add_space(4.0);
                for m in &agg_mods {
                    sub_card_frame(ui, false, |ui| {
                        ui.set_width(ui.available_width());
                        row_right_first(
                            ui,
                            |ui| {
                                if secondary_button(ui, true, i18n::tr("安装", "Install")).clicked()
                                {
                                    single_slug = Some(m.slug.to_string());
                                }
                            },
                            |ui| {
                                ui.vertical(|ui| {
                                    truncated_label(
                                        ui,
                                        m.name,
                                        theme::FONT_BODY,
                                        p.text_primary,
                                        true,
                                    );
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(m.description)
                                                .size(theme::FONT_CAPTION)
                                                .color(p.text_secondary),
                                        )
                                        .wrap(),
                                    );
                                });
                            },
                        );
                    });
                    ui.add_space(4.0);
                }
            }

            ui.add_space(8.0);
            ui.horizontal_wrapped(|ui| {
                if primary_button(
                    ui,
                    !core_mods.is_empty(),
                    &format!(
                        "⚡ {} ({})",
                        i18n::tr("一键安装核心必装", "Install Core Pack"),
                        core_mods.len()
                    ),
                    egui::vec2(204.0, 36.0),
                )
                .clicked()
                {
                    app.trigger_install_perf_mods(
                        core_mods.iter().map(|r| r.slug.to_string()).collect(),
                    );
                }

                if secondary_button(
                    ui,
                    !recs.is_empty(),
                    &format!(
                        "🔥 {} ({})",
                        i18n::tr("一键安装核心 + 激进全部", "Install Core + Aggressive"),
                        recs.len()
                    ),
                )
                .clicked()
                {
                    app.trigger_install_perf_mods(recs.iter().map(|r| r.slug.to_string()).collect());
                }
            });

            if let Some(slug) = single_slug {
                app.trigger_install_perf_mods(vec![slug]);
            }
        });
    });
}
