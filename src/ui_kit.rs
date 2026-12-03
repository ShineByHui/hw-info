//! 可复用的界面组件：统计卡片、进度条、曲线图和环形仪表。

use std::collections::VecDeque;

use cpui::{Color, Font, IconName, Rect, Sizing, Style, Theme, Ui};

/// 图标加淡色底，用于卡片标题与导航。
pub fn icon_badge(ui: &mut Ui<'_>, theme: &Theme, icon: IconName, color: Color, side: f32) {
    let _ = ui
        .container(
            Style::row()
                .size(side, side)
                .center()
                .bg(color.alpha(0.14))
                .rounded(theme.radius_sm),
        )
        .children(|ui| {
            let _ = ui.icon(icon).size(side * 0.55).text_color(color);
        });
}

/// 卡片标题行：图标、标题、右侧备注。
pub fn card_title(
    ui: &mut Ui<'_>,
    theme: &Theme,
    icon: IconName,
    color: Color,
    title: &str,
    note: &str,
) {
    ui.row()
        .w_fill()
        .items_center()
        .gap(8)
        .children(|ui| {
            let _ = ui.icon(icon).size(15.0).text_color(color);
            ui.text(title).font_semibold().text_size(13.5);
            if !note.is_empty() {
                ui.spacer();
                ui.text(note).text_sm().text_color(theme.muted_foreground);
            }
        });
}

/// 概览页的指标卡。
pub fn stat_tile(
    ui: &mut Ui<'_>,
    theme: &Theme,
    icon: IconName,
    color: Color,
    label: &str,
    value: String,
    sub: String,
    ratio: Option<f64>,
) {
    let _ = ui.card().h(152).children(|ui| {
        ui.row().w_fill().gap(10).children(|ui| {
            icon_badge(ui, theme, icon, color, 28.0);
            ui.text(label).text_sm().muted().self_center();
            ui.spacer();
        });
        ui.spacer();
        ui.text(value).text_size(19.0).font_semibold().truncate();
        ui.text(sub).text_sm().muted().truncate();
        if let Some(ratio) = ratio {
            usage_bar(ui, ratio, crate::format::load_color(theme, ratio), 6.0);
        }
    });
}

/// 细长的圆角进度条。
pub fn usage_bar(ui: &mut Ui<'_>, fraction: f64, color: Color, height: f32) {
    let fraction = fraction.clamp(0.0, 1.0);
    let _ = ui.canvas(Sizing::FILL, height).paint(move |p| {
        let (w, h) = p.size();
        if w <= 0.5 || h <= 0.5 {
            return;
        }
        p.rounded(Rect::new(0.0, 0.0, w, h), h / 2.0, p.theme().muted);
        if fraction > 0.0 {
            let filled = ((w as f64 * fraction) as f32).max(h).min(w);
            p.rounded(Rect::new(0.0, 0.0, filled, h), h / 2.0, color);
        }
    });
}

/// 带面积填充的折线图，从右向左滚动显示历史采样。
pub fn area_chart(
    ui: &mut Ui<'_>,
    data: &VecDeque<f32>,
    max: f32,
    color: Color,
    height: f32,
    caption: String,
) {
    let values: Vec<f32> = data.iter().copied().collect();
    let max = max.max(0.001);
    let _ = ui.canvas(Sizing::FILL, height).paint(move |p| {
        let (w, h) = p.size();
        if w <= 1.0 || h <= 1.0 {
            return;
        }
        let theme = *p.theme();
        for i in 1..4 {
            let y = h * i as f32 / 4.0;
            p.line((0.0, y), (w, y), 1.0, theme.border.alpha(0.45));
        }
        if values.len() < 2 {
            p.text(
                Font::ui(11.0),
                (8.0, h / 2.0 - 6.0),
                "正在采样…",
                theme.muted_foreground,
            );
            return;
        }

        let n = values.len();
        let step = w / (crate::app::HISTORY as f32 - 1.0);
        let start = w - step * (n.saturating_sub(1)) as f32;
        let mut points = Vec::with_capacity(n);
        for (i, value) in values.iter().enumerate() {
            let x = start + i as f32 * step;
            let normalized = (value.clamp(0.0, max) / max) as f32;
            let y = h - 4.0 - normalized * (h - 12.0);
            points.push((x, y));
        }

        // 面积：逐段填充到基线，避免依赖多边形填充。
        for pair in points.windows(2) {
            let (x0, y0) = pair[0];
            let (x1, _) = pair[1];
            p.rect(
                Rect::new(x0, y0, (x1 - x0).max(0.8), h - y0),
                color.alpha(0.13),
            );
        }
        for pair in points.windows(2) {
            p.line(pair[0], pair[1], 2.0, color);
        }

        p.text(Font::ui(10.0), (4.0, 2.0), &caption, theme.muted_foreground);
    });
}

/// 环形仪表（用多段粗线拼出圆弧）。
pub fn ring_gauge(
    ui: &mut Ui<'_>,
    fraction: f64,
    color: Color,
    size: f32,
    value: String,
    caption: String,
) {
    let fraction = fraction.clamp(0.0, 1.0);
    let _ = ui.canvas(size, size).paint(move |p| {
        let (w, h) = p.size();
        if w <= 1.0 || h <= 1.0 {
            return;
        }
        let theme = *p.theme();
        let center = (w / 2.0, h / 2.0);
        let radius = w.min(h) / 2.0 - 12.0;
        let thickness = 10.0;

        p.circle(center, radius, thickness, theme.muted);

        if fraction > 0.001 {
            let steps = ((fraction * 160.0) as usize).max(2);
            let start = -std::f32::consts::FRAC_PI_2;
            let mut previous = (
                center.0 + start.cos() * radius,
                center.1 + start.sin() * radius,
            );
            for i in 1..=steps {
                let angle =
                    start + std::f32::consts::TAU * fraction as f32 * (i as f32 / steps as f32);
                let point = (
                    center.0 + angle.cos() * radius,
                    center.1 + angle.sin() * radius,
                );
                p.line(previous, point, thickness, color);
                previous = point;
            }
        }

        let font = Font::ui(25.0).bold();
        let width = p.measure(font, &value);
        p.text(
            font,
            (center.0 - width / 2.0, center.1 - 21.0),
            &value,
            theme.foreground,
        );
        let small = Font::ui(11.0);
        let width = p.measure(small, &caption);
        p.text(
            small,
            (center.0 - width / 2.0, center.1 + 12.0),
            &caption,
            theme.muted_foreground,
        );
    });
}

/// 键值对行：左标签、右数值。
pub fn kv(ui: &mut Ui<'_>, theme: &Theme, key: &str, value: impl std::fmt::Display) {
    ui.row().w_fill().gap(12).children(|ui| {
        ui.text(key).text_sm().text_color(theme.muted_foreground).w(92);
        ui.text(value)
            .text_sm()
            .text_color(theme.foreground)
            .w_fill()
            .truncate();
    });
}

/// 小号的统计数字块（标签在上、数值在下）。
pub fn metric(ui: &mut Ui<'_>, theme: &Theme, label: &str, value: String) {
    ui.column().gap(2).children(|ui| {
        ui.text(value).text_size(18.0).font_semibold();
        ui.text(label).text_sm().text_color(theme.muted_foreground);
    });
}
