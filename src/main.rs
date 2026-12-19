//! 系统硬件信息 —— 基于 CPUI（CPU 渲染的即时模式 UI 框架）的桌面工具。

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod about;
mod app;
mod dmi;
mod format;
mod icon;
mod info;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
mod pages;
mod summary;
mod ui_kit;
#[cfg(target_os = "linux")]
mod x11_startup;
#[cfg(windows)]
mod wmi;

use cpui::{Appearance, Bitmap, Color, Options, Theme};

fn main() -> Result<(), cpui::Error> {
    // 提权子进程模式：只把 SMBIOS 表写到 stdout，不创建窗口。
    #[cfg(target_os = "linux")]
    if std::env::args().skip(1).any(|arg| arg == "--dump-dmi") {
        dump_dmi();
    }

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

    #[cfg(target_os = "linux")]
    prefer_x11();

    // 从启动台/应用菜单启动时，桌面环境在等 startup-notification 的完成信号；
    // 不补上它就一直显示等待光标。放在 run 之前：线程会等窗口映射后再收尾。
    #[cfg(target_os = "linux")]
    x11_startup::notify_finished();

    cpui::run(options, app::HwApp::new())
}

/// `--dump-dmi`：把 SMBIOS 结构表原样写到 stdout。
///
/// 由应用通过 `pkexec` 以 root 调起，只做这一件事，写完就退出；
/// 主进程始终以普通用户身份运行，不需要任何常驻权限。
#[cfg(target_os = "linux")]
fn dump_dmi() -> ! {
    use std::io::Write;
    match std::fs::read("/sys/firmware/dmi/tables/DMI") {
        Ok(table) if !table.is_empty() => {
            let mut stdout = std::io::stdout().lock();
            let _ = stdout.write_all(&table);
            let _ = stdout.flush();
            std::process::exit(0);
        }
        Ok(_) => eprintln!("SMBIOS 表为空：固件没有提供内存条信息"),
        Err(error) => eprintln!("无法读取 SMBIOS 表：{error}"),
    }
    std::process::exit(1);
}

/// Linux 上优先走 X11（XWayland），让窗口管理器画标题栏。
///
/// GNOME 的 Wayland 会话不提供 `zxdg_decoration_manager_v1`，winit 于是自己画标题栏
/// （sctk-adwaita）。它渲染标题只用单一字体、没有回退链，字体里查不到汉字就把整条标题
/// 画成方框；而界面正文是 CPUI 自己排版的，有中文回退，所以只有标题难看。
/// 交给 XWayland 后标题栏由窗口管理器用 Pango 绘制，中文正常。
///
/// 没有 XWayland（`DISPLAY` 未设置）时继续用 Wayland；想强制用原生 Wayland 的，
/// 设环境变量 `HW_INFO_NATIVE_WAYLAND=1`。
#[cfg(target_os = "linux")]
fn prefer_x11() {
    if std::env::var_os("HW_INFO_NATIVE_WAYLAND").is_some() {
        return;
    }
    if std::env::var_os("DISPLAY").is_none() {
        return;
    }
    // SAFETY: 此时还没创建窗口与任何线程，环境变量只被本线程读写。
    unsafe { std::env::remove_var("WAYLAND_DISPLAY") };
}

/// 窗口图标与 exe 资源共用 [`icon::rgba`] 的绘制结果。
fn window_icon() -> Result<Bitmap, String> {
    const SIDE: u32 = 64;
    Bitmap::from_rgba(SIDE, SIDE, icon::rgba(SIDE)).ok_or_else(|| "图标像素无效".to_string())
}
