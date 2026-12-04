//! 系统硬件信息 —— 基于 CPUI（CPU 渲染的即时模式 UI 框架）的桌面工具。

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod dmi;
mod format;
mod icon;
mod info;
mod pages;
mod summary;
mod ui_kit;
#[cfg(windows)]
mod wmi;

use cpui::{Appearance, Bitmap, Color, Options, Theme};

fn main() -> Result<(), cpui::Error> {
    let accent = Color::hex(icon::ACCENT);
    let light = Theme::light().with_accent(accent).with_radius(10.0);
    let dark = Theme::dark().with_accent(accent).with_radius(10.0);

    let mut options = Options::new("系统硬件信息")
        .size(1240, 820)
        .min_size(1000, 660)
        .appearance(Appearance::Dark)
        .themes(light, dark)
        .locale(cpui::Locale::zh_cn());

    // Linux 上由 fontconfig 按语言挑字体，这里固定成简体中文，
    // 免得系统 locale 是日文/韩文时汉字被挑成别的字形。
    #[cfg(target_os = "linux")]
    {
        let mut fonts = cpui::FontSet::default();
        fonts.cjk_language = Some("zh-cn".to_string());
        options = options.fonts(fonts);
    }

    if let Ok(icon) = window_icon() {
        options = options.icon(icon);
    }

    cpui::run(options, app::HwApp::new())
}

/// 窗口图标与 exe 资源共用 [`icon::rgba`] 的绘制结果。
fn window_icon() -> Result<Bitmap, String> {
    const SIDE: u32 = 64;
    Bitmap::from_rgba(SIDE, SIDE, icon::rgba(SIDE)).ok_or_else(|| "图标像素无效".to_string())
}
