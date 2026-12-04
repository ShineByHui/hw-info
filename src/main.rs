//! 系统硬件信息 —— 基于 CPUI（CPU 渲染的即时模式 UI 框架）的桌面工具。

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod dmi;
mod fonts;
mod format;
mod info;
mod pages;
mod summary;
mod ui_kit;
#[cfg(windows)]
mod wmi;

use cpui::{Appearance, Bitmap, Color, Options, Theme};

const ACCENT: u32 = 0x4f8cff;

fn main() -> Result<(), cpui::Error> {
    let accent = Color::hex(ACCENT);
    let light = Theme::light().with_accent(accent).with_radius(10.0);
    let dark = Theme::dark().with_accent(accent).with_radius(10.0);

    let mut options = Options::new("系统硬件信息")
        .size(1240, 820)
        .min_size(1000, 660)
        .appearance(Appearance::Dark)
        .themes(light, dark)
        .locale(cpui::Locale::zh_cn());

    // Linux 的字体完全取决于系统装了哪些字体：让字体系统按中文挑选字形，
    // 并把扫描到的中文字体文件作为回退。其他平台自带中文字形，保持默认。
    #[cfg(target_os = "linux")]
    {
        use cpui::{FontSet, FontSpec};

        let mut set = FontSet::default();
        set.cjk_language = Some("zh-cn".to_string());
        if let Some(font) = fonts::cjk_font() {
            set.ui.push(FontSpec::Path(font));
        }
        options = options.fonts(set);
    }

    if let Ok(icon) = window_icon() {
        options = options.icon(icon);
    }

    cpui::run(options, app::HwApp::new())
}

/// 生成一枚 64×64 的芯片风格窗口图标。
fn window_icon() -> Result<Bitmap, String> {
    const SIDE: u32 = 64;
    let mut pixels = vec![0u8; (SIDE * SIDE * 4) as usize];
    let accent = Color::hex(ACCENT);
    let accent = [accent.r, accent.g, accent.b];
    let dark = [13.0 / 255.0, 18.0 / 255.0, 26.0 / 255.0];

    let inside_round = |x: f32, y: f32, lo: f32, hi: f32, r: f32| -> bool {
        let cx = x.clamp(lo + r, hi - r);
        let cy = y.clamp(lo + r, hi - r);
        let (dx, dy) = (x - cx, y - cy);
        dx * dx + dy * dy <= r * r
    };

    for y in 0..SIDE {
        for x in 0..SIDE {
            let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
            let i = ((y * SIDE + x) * 4) as usize;
            if !inside_round(fx, fy, 2.0, 62.0, 13.0) {
                continue;
            }
            let mut rgb = accent;
            // 芯片本体
            if inside_round(fx, fy, 17.0, 47.0, 6.0) {
                rgb = dark;
            }
            // 引脚
            let pin = (7..=57).any(|p| (fx - p as f32).abs() < 1.4)
                && ((fy > 13.0 && fy < 17.0) || (fy > 47.0 && fy < 51.0));
            let pin_v = (7..=57).any(|p| (fy - p as f32).abs() < 1.4)
                && ((fx > 13.0 && fx < 17.0) || (fx > 47.0 && fx < 51.0));
            if pin || pin_v {
                rgb = accent;
            }
            pixels[i] = (rgb[0] * 255.0).round() as u8;
            pixels[i + 1] = (rgb[1] * 255.0).round() as u8;
            pixels[i + 2] = (rgb[2] * 255.0).round() as u8;
            pixels[i + 3] = 255;
        }
    }
    Bitmap::from_rgba(SIDE, SIDE, pixels).ok_or_else(|| "图标像素无效".to_string())
}
