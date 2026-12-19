use egui::RichText;

use crate::app::LauncherApp;
use crate::model::task::LogLevel;
use crate::ui::{card_frame, i18n, page_header_with_actions, secondary_button, theme};

/// 游戏与安装器实时日志页面
pub fn render_logs(app: &mut LauncherApp, ui: &mut egui::Ui) {
    let p = theme::current();
    page_header_with_actions(
        ui,
        i18n::tr("实时运行日志", "Runtime Logs"),
        i18n::tr(
            "捕获游戏客户端与 Forge/NeoForge 安装器的 stdout / stderr 完整输出",
            "Live stdout / stderr capture from Minecraft and Forge/NeoForge installers",
        ),
        |ui| {
            if secondary_button(ui, true, i18n::tr("清空日志", "Clear")).clicked() {
                app.logs.clear();
            }
            if secondary_button(ui, !app.logs.is_empty(), i18n::tr("复制全部日志", "Copy All")).clicked() {
                let all_text: String = app
                    .logs
                    .iter()
                    .map(|l| format!("[{}] {}", l.timestamp, l.text))
                    .collect::<Vec<_>>()
                    .join("\n");
                ui.ctx().copy_text(all_text);
                app.show_toast(
                    false,
                    i18n::tr("已复制全部日志到剪贴板", "Copied logs to clipboard"),
                );
            }
            ui.checkbox(
                &mut app.logs_auto_scroll,
                i18n::tr("自动滚动到底部", "Auto-scroll"),
            );
        },
    );

    card_frame(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.set_min_height((ui.available_height() - 14.0).max(160.0));

        if app.logs.is_empty() {
            ui.label(
                RichText::new(i18n::tr(
                    "暂无日志输出，启动游戏或安装加载器后会在此实时显示。",
                    "No logs yet. Launch the game or install a loader to stream logs here.",
                ))
                .size(theme::FONT_BODY)
                .color(p.text_muted),
            );
            return;
        }

        egui::ScrollArea::vertical()
            .stick_to_bottom(app.logs_auto_scroll)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                for line in &app.logs {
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
                        .wrap(),
                    );
                }
            });
    });
}
