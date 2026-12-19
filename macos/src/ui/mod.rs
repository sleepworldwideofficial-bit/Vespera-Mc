pub mod accounts;
pub mod ai_modpack;
pub mod config_editor;
pub mod download_mc;
pub mod download_mods;
pub mod home;
pub mod i18n;
pub mod logs;
pub mod performance;
pub mod settings;
pub mod sidebar;
pub mod theme;
pub mod versions;

use egui::{Color32, Pos2, RichText, Rounding, Stroke, Ui};

use crate::model::loader::LoaderKind;

/// 绘制一级现代圆角卡片容器
pub fn card_frame(ui: &mut Ui, add_contents: impl FnOnce(&mut Ui)) {
    let p = theme::current();
    egui::Frame::none()
        .fill(p.surface)
        .stroke(Stroke::new(1.0_f32, p.border))
        .rounding(Rounding::same(12.0))
        .inner_margin(egui::Margin::same(16.0))
        .show(ui, add_contents);
}

/// 带悬浮平滑过渡的交互式卡片容器
pub fn animated_card_frame(
    ui: &mut Ui,
    id_salt: impl std::hash::Hash,
    anim_enabled: bool,
    add_contents: impl FnOnce(&mut Ui),
) {
    let p = theme::current();
    let id = ui.make_persistent_id(id_salt);
    let hovered = ui.rect_contains_pointer(ui.available_rect_before_wrap());
    let t = if anim_enabled {
        ui.ctx().animate_bool_with_time(id, hovered, 0.18)
    } else if hovered {
        1.0
    } else {
        0.0
    };
    let fill = theme::mix_color(p.surface, p.surface_elevated, t * 0.55);
    let border = theme::mix_color(p.border, p.accent, t * 0.45);

    egui::Frame::none()
        .fill(fill)
        .stroke(Stroke::new(1.0_f32, border))
        .rounding(Rounding::same(12.0))
        .inner_margin(egui::Margin::same(16.0))
        .show(ui, add_contents);
}

/// 绘制内嵌次级卡片（支持高亮选中态）
pub fn sub_card_frame(ui: &mut Ui, selected: bool, add_contents: impl FnOnce(&mut Ui)) {
    let p = theme::current();
    egui::Frame::none()
        .fill(if selected {
            p.accent_soft
        } else {
            p.surface_elevated
        })
        .stroke(Stroke::new(
            1.0_f32,
            if selected { p.border_active } else { p.border },
        ))
        .rounding(Rounding::same(10.0))
        .inner_margin(egui::Margin::same(11.0))
        .show(ui, add_contents);
}

/// 防重叠标准行：先从右侧分配按钮/徽章，剩余空间交由左侧并自动截断（支持透传可变状态避免双闭包借用冲突）
pub fn row_right_first_with<S>(
    ui: &mut Ui,
    state: &mut S,
    add_right: impl FnOnce(&mut Ui, &mut S),
    add_left: impl FnOnce(&mut Ui, &mut S),
) {
    ui.horizontal(|ui| {
        ui.set_width(ui.available_width());
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            add_right(ui, state);
            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                ui.set_min_width(0.0);
                add_left(ui, state);
            });
        });
    });
}

/// 防重叠标准行：先从右侧分配按钮/徽章，剩余空间交由左侧并自动截断
pub fn row_right_first(
    ui: &mut Ui,
    add_right: impl FnOnce(&mut Ui),
    add_left: impl FnOnce(&mut Ui),
) {
    let mut unit = ();
    row_right_first_with(
        ui,
        &mut unit,
        |ui, _| add_right(ui),
        |ui, _| add_left(ui),
    );
}

/// 单行安全截断文本（超出自动省略并在悬停时展示完整文本，绝不溢出重叠）
pub fn truncated_label(ui: &mut Ui, text: &str, size: f32, color: Color32, bold: bool) {
    let mut rt = RichText::new(text).size(size).color(color);
    if bold {
        rt = rt.strong();
    }
    let resp = ui.add(egui::Label::new(rt).truncate());
    if !text.is_empty() {
        resp.on_hover_text(text);
    }
}

/// 统一页面头部（左标题 + 右操作按钮，第二行副标题自动换行）
pub fn page_header_with_actions(
    ui: &mut Ui,
    title: &str,
    subtitle: &str,
    add_actions: impl FnOnce(&mut Ui),
) {
    let p = theme::current();
    row_right_first(ui, add_actions, |ui| {
        truncated_label(ui, title, theme::FONT_TITLE, p.text_primary, true);
    });
    if !subtitle.is_empty() {
        ui.add(
            egui::Label::new(
                RichText::new(subtitle)
                    .size(theme::FONT_BODY)
                    .color(p.text_secondary),
            )
            .wrap(),
        );
    }
    ui.add_space(8.0);
}

/// 带右侧操作按钮的路径展示行（路径自动省略并在悬停时显示完整路径）
pub fn path_row_with_actions(
    ui: &mut Ui,
    prefix: &str,
    path: &str,
    add_actions: impl FnOnce(&mut Ui),
) {
    let p = theme::current();
    let full = if prefix.is_empty() {
        path.to_string()
    } else {
        format!("{prefix}{path}")
    };
    row_right_first(ui, add_actions, |ui| {
        truncated_label(ui, &full, theme::FONT_CAPTION, p.text_muted, false);
    });
}

/// 按比例分配精确宽度的双栏布局（支持透传可变状态避免双闭包借用冲突）
pub fn two_column_split_with<S>(
    ui: &mut Ui,
    state: &mut S,
    left_ratio: f32,
    gap: f32,
    add_left: impl FnOnce(&mut Ui, &mut S),
    add_right: impl FnOnce(&mut Ui, &mut S),
) {
    let total_w = ui.available_width().max(360.0);
    let left_w = ((total_w - gap) * left_ratio).floor().max(200.0);
    let right_w = (total_w - gap - left_w).floor().max(220.0);
    let avail_h = ui.available_height().max(260.0);

    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        let (left_rect, _) =
            ui.allocate_exact_size(egui::vec2(left_w, avail_h), egui::Sense::hover());
        ui.allocate_new_ui(
            egui::UiBuilder::new()
                .max_rect(left_rect)
                .layout(egui::Layout::top_down(egui::Align::Min)),
            |ui| {
                ui.set_width(left_w);
                ui.set_max_width(left_w);
                add_left(ui, state);
            },
        );
        ui.add_space(gap);
        let (right_rect, _) =
            ui.allocate_exact_size(egui::vec2(right_w, avail_h), egui::Sense::hover());
        ui.allocate_new_ui(
            egui::UiBuilder::new()
                .max_rect(right_rect)
                .layout(egui::Layout::top_down(egui::Align::Min)),
            |ui| {
                ui.set_width(right_w);
                ui.set_max_width(right_w);
                add_right(ui, state);
            },
        );
    });
}

/// 渲染页面顶部统一标题与副标题
pub fn section_header(ui: &mut Ui, title: &str, subtitle: &str) {
    page_header_with_actions(ui, title, subtitle, |_| {});
}

/// 渲染精致圆角标签徽章
pub fn pill_badge(ui: &mut Ui, text: &str, fg: Color32, bg: Color32) {
    egui::Frame::none()
        .fill(bg)
        .stroke(Stroke::new(1.0_f32, fg.gamma_multiply(0.35)))
        .rounding(Rounding::same(99.0))
        .inner_margin(egui::Margin::symmetric(9.0, 1.0))
        .show(ui, |ui| {
            ui.label(RichText::new(text).size(theme::FONT_BADGE).strong().color(fg));
        });
}

/// 按加载器类型渲染对应色调的徽章
pub fn loader_badge(ui: &mut Ui, loader: LoaderKind) {
    let p = theme::current();
    let (label, fg, bg) = match loader {
        LoaderKind::Vanilla => (i18n::tr("原版", "Vanilla"), p.text_secondary, p.surface_elevated),
        LoaderKind::Fabric => ("Fabric", p.accent, p.accent_soft),
        LoaderKind::Forge => (
            "Forge",
            p.warning,
            theme::mix_color(p.surface, p.warning, 0.16),
        ),
        LoaderKind::NeoForge => (
            "NeoForge",
            p.accent_blue,
            theme::mix_color(p.surface, p.accent_blue, 0.16),
        ),
    };
    pill_badge(ui, label, fg, bg);
}

/// 动态强调色主操作按钮
pub fn primary_button(
    ui: &mut Ui,
    enabled: bool,
    label: &str,
    min_size: egui::Vec2,
) -> egui::Response {
    let p = theme::current();
    let text_color = if enabled { p.accent_text } else { p.text_muted };
    let fill = if enabled {
        p.accent
    } else {
        p.surface_elevated
    };
    let btn = egui::Button::new(
        RichText::new(label)
            .size(theme::FONT_BODY)
            .strong()
            .color(text_color),
    )
    .fill(fill)
    .stroke(Stroke::new(
        1.0_f32,
        if enabled { p.accent } else { p.border },
    ))
    .rounding(Rounding::same(9.0))
    .min_size(min_size);
    ui.add_enabled(enabled, btn)
}

/// 次级描边按钮
pub fn secondary_button(ui: &mut Ui, enabled: bool, label: &str) -> egui::Response {
    let p = theme::current();
    let btn = egui::Button::new(
        RichText::new(label)
            .size(theme::FONT_BODY)
            .color(if enabled { p.text_primary } else { p.text_muted }),
    )
    .fill(p.surface_elevated)
    .stroke(Stroke::new(1.0_f32, p.border))
    .rounding(Rounding::same(8.0))
    .min_size(egui::vec2(0.0, 28.0));
    ui.add_enabled(enabled, btn)
}

/// 统一搜索框（小字号、柔和低对比字体与淡色提示文本）
pub fn search_text_edit(ui: &mut Ui, text: &mut String, hint: &str, width: f32) -> egui::Response {
    let p = theme::current();
    ui.add(
        egui::TextEdit::singleline(text)
            .font(egui::FontId::proportional(theme::FONT_CAPTION))
            .text_color(p.text_secondary)
            .hint_text(
                RichText::new(hint)
                    .size(theme::FONT_CAPTION)
                    .color(p.text_muted.gamma_multiply(0.75)),
            )
            .desired_width(width),
    )
}

/// 渲染内容图标（已加载则显示圆角缩略图，否则绘制首字母柔和占位块）
pub fn draw_content_icon(
    ui: &mut Ui,
    tex_id: Option<egui::TextureId>,
    name: &str,
    size: f32,
    rounding: f32,
) {
    let p = theme::current();
    let (rect, _) = ui.allocate_exact_size(egui::vec2(size, size), egui::Sense::hover());
    if let Some(tid) = tex_id {
        ui.put(
            rect,
            egui::Image::new((tid, rect.size())).rounding(Rounding::same(rounding)),
        );
        ui.painter()
            .rect_stroke(rect, Rounding::same(rounding), Stroke::new(1.0_f32, p.border));
    } else {
        let hash = name
            .bytes()
            .fold(0usize, |acc, b| acc.wrapping_mul(31).wrapping_add(b as usize));
        let choices = [p.accent, p.accent_blue, p.success, p.warning];
        let fg = choices[hash % choices.len()];
        let bg = theme::mix_color(p.surface, fg, 0.20);
        ui.painter()
            .rect_filled(rect, Rounding::same(rounding), bg);
        ui.painter().rect_stroke(
            rect,
            Rounding::same(rounding),
            Stroke::new(1.0_f32, fg.gamma_multiply(0.35)),
        );
        let initial = name
            .chars()
            .next()
            .unwrap_or('?')
            .to_uppercase()
            .to_string();
        let font_sz = if size >= 44.0 {
            theme::FONT_TITLE
        } else {
            theme::FONT_SECTION
        };
        ui.painter().text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            initial,
            egui::FontId::proportional(font_sz),
            fg,
        );
    }
}

/// 使用 egui::Painter 绘制 Vespera 暮星矢量图标
pub fn draw_brand_icon(ui: &mut Ui, size: f32, time: f64, anim_enabled: bool) {
    let p = theme::current();
    let (rect, _) = ui.allocate_exact_size(egui::vec2(size, size), egui::Sense::hover());
    let painter = ui.painter();
    let cx = rect.center().x;
    let cy = rect.center().y;
    let r = size * 0.42;

    let pulse = if anim_enabled {
        ((time * 2.2).sin() as f32 * 0.5 + 0.5).clamp(0.0, 1.0)
    } else {
        0.5
    };

    painter.circle_stroke(
        rect.center(),
        r * 1.12,
        Stroke::new(
            1.2_f32,
            Color32::from_rgba_unmultiplied(
                p.accent.r(),
                p.accent.g(),
                p.accent.b(),
                (70.0 + 70.0 * pulse) as u8,
            ),
        ),
    );

    let top = Pos2::new(cx, cy - r);
    let right_top = Pos2::new(cx + r * 0.86, cy - r * 0.48);
    let center = Pos2::new(cx, cy + r * 0.02);
    let left_top = Pos2::new(cx - r * 0.86, cy - r * 0.48);
    let left_bot = Pos2::new(cx - r * 0.86, cy + r * 0.48);
    let bottom = Pos2::new(cx, cy + r);
    let right_bot = Pos2::new(cx + r * 0.86, cy + r * 0.48);

    painter.add(egui::Shape::convex_polygon(
        vec![top, right_top, center, left_top],
        p.accent,
        Stroke::NONE,
    ));
    painter.add(egui::Shape::convex_polygon(
        vec![left_top, center, bottom, left_bot],
        theme::mix_color(p.accent, Color32::BLACK, 0.28),
        Stroke::NONE,
    ));
    painter.add(egui::Shape::convex_polygon(
        vec![center, right_top, right_bot, bottom],
        theme::mix_color(p.accent, p.accent_blue, 0.55),
        Stroke::NONE,
    ));

    let star_r = r * (0.24 + 0.06 * pulse);
    let star_inner = star_r * 0.28;
    let pts = vec![
        Pos2::new(cx, cy - star_r),
        Pos2::new(cx + star_inner, cy - star_inner),
        Pos2::new(cx + star_r, cy),
        Pos2::new(cx + star_inner, cy + star_inner),
        Pos2::new(cx, cy + star_r),
        Pos2::new(cx - star_inner, cy + star_inner),
        Pos2::new(cx - star_r, cy),
        Pos2::new(cx - star_inner, cy - star_inner),
    ];
    painter.add(egui::Shape::convex_polygon(
        pts,
        Color32::from_rgba_unmultiplied(248, 252, 255, (200.0 + 55.0 * pulse) as u8),
        Stroke::NONE,
    ));
}

/// 带流光条纹动画的现代下载进度条
pub fn shimmer_progress_bar(ui: &mut Ui, ratio: f32, paused: bool, anim_enabled: bool, time: f64) {
    let p = theme::current();
    let ratio = ratio.clamp(0.0, 1.0);
    let (rect, _) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), 9.0), egui::Sense::hover());
    let painter = ui.painter_at(rect);

    painter.rect_filled(rect, Rounding::same(4.5), p.surface_elevated);
    if ratio > 0.005 {
        let fill_w = (rect.width() * ratio).max(8.0);
        let fill_rect = egui::Rect::from_min_size(rect.min, egui::vec2(fill_w, rect.height()));
        let base_color = if paused { p.warning } else { p.accent };
        painter.rect_filled(fill_rect, Rounding::same(4.5), base_color);

        if anim_enabled && !paused && fill_w > 24.0 {
            let phase = (time * 0.9).fract() as f32;
            let stripe_w = 42.0_f32;
            let sx = fill_rect.left() - stripe_w + (fill_w + stripe_w * 2.0) * phase;
            let s_rect = egui::Rect::from_min_size(
                Pos2::new(sx.max(fill_rect.left()), fill_rect.top()),
                egui::vec2(
                    stripe_w.min((fill_rect.right() - sx).max(0.0)),
                    fill_rect.height(),
                ),
            );
            if s_rect.width() > 2.0 {
                painter.rect_filled(
                    s_rect,
                    Rounding::same(4.5),
                    Color32::from_rgba_unmultiplied(255, 255, 255, 65),
                );
            }
        }
    }
    painter.rect_stroke(rect, Rounding::same(4.5), Stroke::new(1.0_f32, p.border));
}

/// 格式化文件大小
pub fn format_bytes(bytes: u64) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{:.1} KB", bytes as f64 / 1024.0)
    } else if bytes < 1024 * 1024 * 1024 {
        format!("{:.2} MB", bytes as f64 / (1024.0 * 1024.0))
    } else {
        format!("{:.2} GB", bytes as f64 / (1024.0 * 1024.0 * 1024.0))
    }
}

/// 格式化实时下载速度
pub fn format_speed(bytes_per_sec: f64) -> String {
    if bytes_per_sec < 1024.0 {
        format!("{:.0} B/s", bytes_per_sec.max(0.0))
    } else if bytes_per_sec < 1024.0 * 1024.0 {
        format!("{:.1} KB/s", bytes_per_sec / 1024.0)
    } else {
        format!("{:.2} MB/s", bytes_per_sec / (1024.0 * 1024.0))
    }
}

/// 格式化下载量显示
pub fn format_downloads(count: u64) -> String {
    if count >= 1_000_000 {
        format!("{:.1}M", count as f64 / 1_000_000.0)
    } else if count >= 1_000 {
        format!("{:.1}K", count as f64 / 1_000.0)
    } else {
        count.to_string()
    }
}
