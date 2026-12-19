use egui::{RichText, Rounding, Stroke};

use crate::app::LauncherApp;
use crate::core::auth::{build_ms_live_authorize_url, PRESET_AUTHLIB_SERVERS};
use crate::model::account::{Account, AccountType, SkinModel};
use crate::ui::{
    card_frame, i18n, pill_badge, primary_button, row_right_first, row_right_first_with,
    section_header, secondary_button, sub_card_frame, theme, truncated_label,
};

/// 账号管理页面（支持微软官方正版 / 第三方外置登录 / 离线账号）
pub fn render_accounts(app: &mut LauncherApp, ui: &mut egui::Ui) {
    let p = theme::current();
    section_header(
        ui,
        i18n::tr("账号管理", "Accounts"),
        i18n::tr(
            "支持微软官方正版、第三方外置登录（LittleSkin 等 Yggdrasil 皮肤站）与离线档案，令牌仅保存在本机",
            "Supports Microsoft official accounts, third-party Yggdrasil/authlib-injector servers, and offline profiles. Tokens are stored locally only.",
        ),
    );

    // 顶部三模式切换标签
    ui.horizontal_wrapped(|ui| {
        for tab in [
            AccountType::Microsoft,
            AccountType::AuthlibInjector,
            AccountType::Offline,
        ] {
            let selected = app.account_tab == tab;
            let btn = egui::Button::new(
                RichText::new(tab.display_name())
                    .size(theme::FONT_BODY)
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
            .min_size(egui::vec2(108.0, 30.0));
            if ui.add(btn).clicked() {
                app.account_tab = tab;
            }
        }
    });
    ui.add_space(8.0);

    match app.account_tab {
        AccountType::Microsoft => render_microsoft_login_card(app, ui),
        AccountType::AuthlibInjector => render_authlib_login_card(app, ui),
        AccountType::Offline => render_offline_create_card(app, ui),
    }

    ui.add_space(10.0);
    render_account_list_card(app, ui);
}

fn render_microsoft_login_card(app: &mut LauncherApp, ui: &mut egui::Ui) {
    let p = theme::current();
    card_frame(ui, |ui| {
        ui.set_width(ui.available_width());
        row_right_first(
            ui,
            |ui| {
                pill_badge(
                    ui,
                    i18n::tr("官方 OAuth · 自动续期", "Official OAuth · Auto Refresh"),
                    p.success,
                    p.accent_soft,
                );
            },
            |ui| {
                ui.label(
                    RichText::new(i18n::tr("微软官方正版登录", "Microsoft Official Sign-In"))
                        .size(theme::FONT_SECTION)
                        .strong()
                        .color(p.text_primary),
                );
            },
        );
        ui.add_space(4.0);
        ui.label(
            RichText::new(i18n::tr(
                "步骤 1：点击下方按钮在浏览器登录微软账号；步骤 2：登录后浏览器会跳转到一个空白页，复制地址栏完整链接粘贴到下方即可完成验证。",
                "Step 1: Open the Microsoft sign-in page in your browser. Step 2: After signing in, copy the full redirected URL from the blank page and paste it below.",
            ))
            .size(theme::FONT_CAPTION)
            .color(p.text_secondary),
        );
        ui.add_space(6.0);

        let mut open_auth = false;
        let mut copy_auth = false;
        ui.horizontal_wrapped(|ui| {
            if primary_button(
                ui,
                !app.ms_logging_in,
                i18n::tr("打开微软登录页", "Open Microsoft Sign-In"),
                egui::vec2(150.0, 30.0),
            )
            .clicked()
            {
                open_auth = true;
            }
            if secondary_button(ui, true, i18n::tr("复制登录链接", "Copy Login URL")).clicked() {
                copy_auth = true;
            }
            if app.ms_logging_in {
                ui.spinner();
                ui.label(
                    RichText::new(i18n::tr("正在验证授权...", "Authenticating..."))
                        .size(theme::FONT_CAPTION)
                        .color(p.accent),
                );
            }
        });
        if open_auth {
            let url = build_ms_live_authorize_url();
            app.open_url(&url);
            app.show_toast(
                false,
                i18n::tr(
                    "已在浏览器打开微软登录页，完成后请粘贴跳转地址",
                    "Microsoft login opened in browser; paste the redirect URL when done",
                ),
            );
        }
        if copy_auth {
            ui.ctx().copy_text(build_ms_live_authorize_url());
            app.show_toast(
                false,
                i18n::tr("已复制微软登录链接", "Microsoft login URL copied"),
            );
        }

        ui.add_space(6.0);
        let mut do_login = false;
        row_right_first_with(
            ui,
            app,
            |ui, app| {
                if primary_button(
                    ui,
                    !app.ms_logging_in && !app.ms_code_input.trim().is_empty(),
                    i18n::tr("完成正版登录", "Complete Sign-In"),
                    egui::vec2(124.0, 30.0),
                )
                .clicked()
                {
                    do_login = true;
                }
            },
            |ui, app| {
                ui.add(
                    egui::TextEdit::singleline(&mut app.ms_code_input)
                        .password(true)
                        .hint_text(i18n::tr(
                            "粘贴跳转后的完整 URL（含 code=...）或纯授权码",
                            "Paste the full redirect URL (containing code=...) or auth code",
                        ))
                        .desired_width(ui.available_width()),
                );
            },
        );
        if do_login {
            app.trigger_ms_login_with_code();
        }

        ui.add_space(6.0);
        let mut do_dc = false;
        let mut open_dc_url: Option<String> = None;
        let mut copy_dc_code: Option<String> = None;
        ui.collapsing(
            RichText::new(i18n::tr(
                "备选：设备码登录（使用自定义 Azure Client ID）",
                "Alternative: Device Code Flow (custom Azure Client ID)",
            ))
            .size(theme::FONT_CAPTION)
            .color(p.text_muted),
            |ui| {
                row_right_first_with(
                    ui,
                    app,
                    |ui, app| {
                        if secondary_button(
                            ui,
                            !app.ms_logging_in && !app.ms_client_id_input.trim().is_empty(),
                            i18n::tr("获取设备码", "Get Device Code"),
                        )
                        .clicked()
                        {
                            do_dc = true;
                        }
                    },
                    |ui, app| {
                        ui.add(
                            egui::TextEdit::singleline(&mut app.ms_client_id_input)
                                .hint_text("Azure App Client ID")
                                .desired_width(ui.available_width()),
                        );
                    },
                );
                if let Some(info) = &app.ms_device_code {
                    ui.add_space(4.0);
                    sub_card_frame(ui, true, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal_wrapped(|ui| {
                            ui.label(
                                RichText::new(format!(
                                    "{}: {}",
                                    i18n::tr("请在浏览器输入代码", "Enter code in browser"),
                                    info.user_code
                                ))
                                .monospace()
                                .strong()
                                .size(theme::FONT_BODY)
                                .color(p.accent),
                            );
                            if ui.small_button(i18n::tr("复制代码", "Copy Code")).clicked() {
                                copy_dc_code = Some(info.user_code.clone());
                            }
                            if ui
                                .small_button(i18n::tr("打开验证页", "Open Verification Page"))
                                .clicked()
                            {
                                open_dc_url = Some(info.verification_uri.clone());
                            }
                        });
                    });
                }
            },
        );
        if do_dc {
            app.trigger_ms_device_code_login();
        }
        if let Some(u) = open_dc_url {
            app.open_url(&u);
        }
        if let Some(c) = copy_dc_code {
            ui.ctx().copy_text(c);
            app.show_toast(false, i18n::tr("已复制设备码", "Device code copied"));
        }
    });
}

fn render_authlib_login_card(app: &mut LauncherApp, ui: &mut egui::Ui) {
    let p = theme::current();
    card_frame(ui, |ui| {
        ui.set_width(ui.available_width());
        row_right_first(
            ui,
            |ui| {
                pill_badge(
                    ui,
                    "Yggdrasil · authlib-injector",
                    p.accent_blue,
                    theme::mix_color(p.surface, p.accent_blue, 0.16),
                );
            },
            |ui| {
                ui.label(
                    RichText::new(i18n::tr(
                        "第三方外置登录（皮肤站）",
                        "Third-Party Authlib-Injector Login",
                    ))
                    .size(theme::FONT_SECTION)
                    .strong()
                    .color(p.text_primary),
                );
            },
        );
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            ui.label(
                RichText::new(i18n::tr("快捷填入：", "Presets:"))
                    .size(theme::FONT_CAPTION)
                    .color(p.text_secondary),
            );
            for (name, url) in PRESET_AUTHLIB_SERVERS {
                if ui.small_button(*name).clicked() {
                    app.authlib_server_input = (*url).to_string();
                }
            }
        });
        ui.add_space(4.0);

        ui.horizontal(|ui| {
            ui.label(
                RichText::new(i18n::tr("服务器地址：", "Server URL:"))
                    .size(theme::FONT_CAPTION)
                    .color(p.text_secondary),
            );
            ui.add(
                egui::TextEdit::singleline(&mut app.authlib_server_input)
                    .hint_text("https://littleskin.cn/api/yggdrasil")
                    .desired_width((ui.available_width() - 8.0).max(160.0)),
            );
        });
        ui.add_space(4.0);

        let mut enter_login = false;
        let mut click_login = false;
        ui.horizontal_wrapped(|ui| {
            ui.label(
                RichText::new(i18n::tr("邮箱/账号：", "Account:"))
                    .size(theme::FONT_CAPTION)
                    .color(p.text_secondary),
            );
            ui.add(
                egui::TextEdit::singleline(&mut app.authlib_user_input)
                    .hint_text(i18n::tr("皮肤站注册邮箱或用户名", "Email or username"))
                    .desired_width(190.0),
            );
            ui.label(
                RichText::new(i18n::tr("密码：", "Password:"))
                    .size(theme::FONT_CAPTION)
                    .color(p.text_secondary),
            );
            let resp = ui.add(
                egui::TextEdit::singleline(&mut app.authlib_pass_input)
                    .password(true)
                    .hint_text(i18n::tr("仅用于换取令牌，绝不保存", "Never stored"))
                    .desired_width(180.0),
            );
            enter_login = resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            click_login = primary_button(
                ui,
                !app.authlib_logging_in
                    && !app.authlib_server_input.trim().is_empty()
                    && !app.authlib_user_input.trim().is_empty()
                    && !app.authlib_pass_input.is_empty(),
                i18n::tr("验证并登录", "Verify & Sign In"),
                egui::vec2(114.0, 30.0),
            )
            .clicked();
            if app.authlib_logging_in {
                ui.spinner();
            }
        });
        ui.label(
            RichText::new(i18n::tr(
                "启动时将自动下载缓存 authlib-injector.jar（优先 BMCLAPI 镜像）并注入游戏参数，明文密码不会落盘。",
                "authlib-injector.jar is cached automatically on launch. Plaintext passwords are never saved to disk.",
            ))
            .size(theme::FONT_BADGE)
            .color(p.text_muted),
        );

        if click_login || enter_login {
            app.trigger_yggdrasil_login();
        }

        // 多角色选择列表
        if let Some(pending) = app.authlib_pending_profiles.clone() {
            ui.add_space(6.0);
            let mut chosen = None;
            sub_card_frame(ui, true, |ui| {
                ui.set_width(ui.available_width());
                ui.label(
                    RichText::new(format!(
                        "{}（{}）：",
                        i18n::tr("请选择要导入的游戏角色", "Select a profile to add"),
                        pending.server_name
                    ))
                    .size(theme::FONT_CAPTION)
                    .strong()
                    .color(p.text_primary),
                );
                ui.horizontal_wrapped(|ui| {
                    for prof in &pending.profiles {
                        if secondary_button(ui, true, &prof.name).clicked() {
                            chosen = Some(prof.clone());
                        }
                    }
                });
            });
            if let Some(prof) = chosen {
                let acc = Account::new_authlib(
                    prof.name.clone(),
                    crate::core::auth::format_uuid_hyphenated(&prof.id),
                    pending.access_token,
                    pending.client_token,
                    pending.api_root,
                    pending.server_name.clone(),
                    pending.prefetched_base64,
                );
                let id = acc.id.clone();
                if let Some(existing) = app.config.accounts.iter_mut().find(|a| a.id == id) {
                    *existing = acc;
                } else {
                    app.config.accounts.push(acc);
                }
                app.config.selected_account_id = Some(id);
                app.authlib_pending_profiles = None;
                app.save_config();
                app.show_toast(
                    false,
                    format!("{}：{}", i18n::tr("已添加角色", "Profile added"), prof.name),
                );
            }
        }
    });
}

fn render_offline_create_card(app: &mut LauncherApp, ui: &mut egui::Ui) {
    let p = theme::current();
    card_frame(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(
            RichText::new(i18n::tr("创建新离线账号", "Create Offline Profile"))
                .size(theme::FONT_SECTION)
                .strong()
                .color(p.text_primary),
        );
        ui.add_space(6.0);

        let mut enter_pressed = false;
        let mut clicked_add = false;
        row_right_first_with(
            ui,
            app,
            |ui, app| {
                clicked_add = primary_button(
                    ui,
                    !app.new_account_name.trim().is_empty(),
                    i18n::tr("添加账号", "Add Account"),
                    egui::vec2(104.0, 30.0),
                )
                .clicked();
            },
            |ui, app| {
                ui.label(
                    RichText::new(i18n::tr("玩家用户名：", "Username:"))
                        .size(theme::FONT_BODY)
                        .color(p.text_secondary),
                );
                let w = ui.available_width().clamp(140.0, 320.0);
                let resp = ui.add(
                    egui::TextEdit::singleline(&mut app.new_account_name)
                        .hint_text(i18n::tr("例如 Steve 或 Alex", "e.g. Steve or Alex"))
                        .desired_width(w),
                );
                enter_pressed =
                    resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            },
        );

        if clicked_add || enter_pressed {
            match Account::new_offline(&app.new_account_name) {
                Ok(acc) => {
                    if app.config.accounts.iter().any(|a| {
                        a.account_type == AccountType::Offline
                            && a.username.eq_ignore_ascii_case(&acc.username)
                    }) {
                        app.show_toast(
                            true,
                            i18n::tr("已存在同名离线账号", "Offline account already exists"),
                        );
                    } else {
                        let id = acc.id.clone();
                        let name = acc.username.clone();
                        app.config.accounts.push(acc);
                        app.config.selected_account_id = Some(id);
                        app.new_account_name.clear();
                        app.save_config();
                        app.show_toast(
                            false,
                            format!(
                                "{}：{name}",
                                i18n::tr("已添加离线账号", "Added offline account")
                            ),
                        );
                    }
                }
                Err(e) => app.show_toast(true, e.to_string()),
            }
        }
    });
}

fn render_account_list_card(app: &mut LauncherApp, ui: &mut egui::Ui) {
    let p = theme::current();
    card_frame(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(
            RichText::new(format!(
                "{}（{}）",
                i18n::tr("已有账号列表", "Saved Accounts"),
                app.config.accounts.len()
            ))
            .size(theme::FONT_SECTION)
            .strong()
            .color(p.text_primary),
        );
        ui.add_space(8.0);

        if app.config.accounts.is_empty() {
            ui.label(
                RichText::new(i18n::tr(
                    "暂无账号，请在上方选择登录方式添加。",
                    "No accounts yet. Use any tab above to sign in or add a profile.",
                ))
                .size(theme::FONT_BODY)
                .color(p.text_muted),
            );
            return;
        }

        let mut select_id: Option<String> = None;
        let mut delete_id: Option<String> = None;
        let mut refresh_id: Option<String> = None;
        let mut pick_skin_id: Option<String> = None;
        let mut toggle_model_id: Option<String> = None;
        let mut clear_skin_id: Option<String> = None;
        let active_id = app.config.active_account().map(|a| a.id.clone());
        let refreshing_id = app.account_refreshing_id.clone();

        let acc_list = app.config.accounts.clone();
        let head_texs: Vec<Option<egui::TextureId>> = acc_list
            .iter()
            .map(|acc| app.get_skin_head_texture(acc))
            .collect();

        let scroll_h = (ui.available_height() - 16.0).max(150.0);
        egui::ScrollArea::vertical()
            .max_height(scroll_h)
            .show(ui, |ui| {
                for (idx, acc) in acc_list.iter().enumerate() {
                    let is_selected = active_id.as_deref() == Some(acc.id.as_str());
                    let is_offline = acc.account_type == AccountType::Offline;
                    let has_skin = is_offline && acc.skin_path.as_ref().is_some_and(|s| s.is_file());
                    let head_tex = head_texs[idx];

                    sub_card_frame(ui, is_selected, |ui| {
                        ui.set_width(ui.available_width());
                        row_right_first(
                            ui,
                            |ui| {
                                if ui
                                    .button(RichText::new(i18n::tr("删除", "Delete")).color(p.danger))
                                    .clicked()
                                {
                                    delete_id = Some(acc.id.clone());
                                }
                                if !is_offline {
                                    let busy = refreshing_id.as_deref() == Some(acc.id.as_str());
                                    if secondary_button(
                                        ui,
                                        !busy,
                                        if busy {
                                            i18n::tr("刷新中...", "Refreshing...")
                                        } else {
                                            i18n::tr("刷新凭据", "Refresh")
                                        },
                                    )
                                    .clicked()
                                    {
                                        refresh_id = Some(acc.id.clone());
                                    }
                                } else {
                                    if has_skin
                                        && secondary_button(
                                            ui,
                                            true,
                                            i18n::tr("恢复默认皮肤", "Reset Skin"),
                                        )
                                        .clicked()
                                    {
                                        clear_skin_id = Some(acc.id.clone());
                                    }
                                    if has_skin
                                        && secondary_button(
                                            ui,
                                            true,
                                            acc.skin_model.display_name(),
                                        )
                                        .clicked()
                                    {
                                        toggle_model_id = Some(acc.id.clone());
                                    }
                                    if secondary_button(
                                        ui,
                                        true,
                                        i18n::tr("导入皮肤", "Import Skin"),
                                    )
                                    .clicked()
                                    {
                                        pick_skin_id = Some(acc.id.clone());
                                    }
                                }
                                if !is_selected
                                    && ui.button(i18n::tr("设为当前", "Use")).clicked()
                                {
                                    select_id = Some(acc.id.clone());
                                }
                            },
                            |ui| {
                                ui.horizontal(|ui| {
                                    let (av_rect, _) = ui.allocate_exact_size(
                                        egui::vec2(36.0, 36.0),
                                        egui::Sense::hover(),
                                    );
                                    if let Some(tid) = head_tex {
                                        ui.put(
                                            av_rect,
                                            egui::Image::new((tid, av_rect.size()))
                                                .rounding(Rounding::same(6.0)),
                                        );
                                        ui.painter().rect_stroke(
                                            av_rect,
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
                                        ui.painter().rect_filled(
                                            av_rect,
                                            Rounding::same(6.0),
                                            p.accent_soft,
                                        );
                                        ui.painter().rect_stroke(
                                            av_rect,
                                            Rounding::same(6.0),
                                            Stroke::new(1.0_f32, p.border),
                                        );
                                        ui.painter().text(
                                            av_rect.center(),
                                            egui::Align2::CENTER_CENTER,
                                            initial,
                                            egui::FontId::proportional(theme::FONT_SECTION),
                                            p.accent,
                                        );
                                    }

                                    ui.vertical(|ui| {
                                        ui.horizontal_wrapped(|ui| {
                                            truncated_label(
                                                ui,
                                                &acc.username,
                                                theme::FONT_SECTION,
                                                p.text_primary,
                                                true,
                                            );
                                            let (badge_col, badge_bg) = match acc.account_type {
                                                AccountType::Microsoft => (p.success, p.accent_soft),
                                                AccountType::AuthlibInjector => (
                                                    p.accent_blue,
                                                    theme::mix_color(p.surface, p.accent_blue, 0.16),
                                                ),
                                                AccountType::Offline => {
                                                    (p.text_secondary, p.surface_elevated)
                                                }
                                            };
                                            pill_badge(
                                                ui,
                                                acc.account_type.display_name(),
                                                badge_col,
                                                badge_bg,
                                            );
                                            if is_selected {
                                                pill_badge(
                                                    ui,
                                                    i18n::tr("当前", "Active"),
                                                    p.accent,
                                                    p.accent_soft,
                                                );
                                            }
                                            if acc.account_type == AccountType::Microsoft
                                                && acc.is_token_expired()
                                            {
                                                pill_badge(
                                                    ui,
                                                    i18n::tr("待续期", "Expired"),
                                                    p.warning,
                                                    theme::mix_color(p.surface, p.warning, 0.18),
                                                );
                                            }
                                            if has_skin {
                                                pill_badge(
                                                    ui,
                                                    i18n::tr("自定义皮肤", "Custom Skin"),
                                                    p.accent_blue,
                                                    theme::mix_color(p.surface, p.accent_blue, 0.16),
                                                );
                                            }
                                        });
                                        let sub = match acc.account_type {
                                            AccountType::AuthlibInjector => format!(
                                                "{} · UUID: {}",
                                                acc.authlib_server_name
                                                    .as_deref()
                                                    .unwrap_or("Yggdrasil"),
                                                acc.uuid
                                            ),
                                            _ => format!("UUID: {}", acc.uuid),
                                        };
                                        ui.label(
                                            RichText::new(sub)
                                                .monospace()
                                                .size(theme::FONT_CAPTION)
                                                .color(p.text_muted),
                                        );
                                    });
                                });
                            },
                        );
                    });
                    ui.add_space(6.0);
                }
            });

        if let Some(id) = select_id {
            app.config.selected_account_id = Some(id);
            app.save_config();
            app.show_toast(false, i18n::tr("已切换当前账号", "Active account switched"));
        }
        if let Some(id) = delete_id {
            app.config.accounts.retain(|a| a.id != id);
            app.skin_textures.remove(&id);
            if app.config.selected_account_id.as_deref() == Some(id.as_str()) {
                app.config.selected_account_id = app.config.accounts.first().map(|a| a.id.clone());
            }
            app.save_config();
            app.show_toast(false, i18n::tr("已删除账号", "Account removed"));
        }
        if let Some(id) = refresh_id {
            app.trigger_refresh_account(id);
        }
        if let Some(id) = pick_skin_id {
            app.trigger_pick_skin(id);
        }
        if let Some(id) = toggle_model_id {
            if let Some(acc) = app.config.accounts.iter_mut().find(|a| a.id == id) {
                acc.skin_model = match acc.skin_model {
                    SkinModel::Classic => SkinModel::Slim,
                    SkinModel::Slim => SkinModel::Classic,
                };
                let label = acc.skin_model.display_name();
                app.save_config();
                app.show_toast(false, format!("{}: {label}", i18n::tr("已切换皮肤模型", "Skin model set to")));
            }
        }
        if let Some(id) = clear_skin_id {
            if let Some(acc) = app.config.accounts.iter_mut().find(|a| a.id == id) {
                if let Some(old_path) = acc.skin_path.take() {
                    let _ = std::fs::remove_file(old_path);
                }
            }
            app.skin_textures.remove(&id);
            app.save_config();
            app.show_toast(false, i18n::tr("已恢复默认皮肤", "Default skin restored"));
        }
    });
}
