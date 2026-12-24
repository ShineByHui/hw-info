//! 主界面：侧边导航、顶部控制栏，以及八个硬件信息页面。

use cpui::{Align, Color, FileDialog, IconName, Sizing, Style, Theme, Ui};

use crate::about;
use crate::app::{HwApp, Tab, ViewMode};
use crate::format::{
    disk_kind, fmt_bytes, fmt_freq, fmt_percent, fmt_rate, fmt_uint, fmt_unix_utc, fmt_uptime,
    load_color,
};
use crate::info::{BasicInfo, MEMORY_TITLE};
use crate::ui_kit::{
    area_chart, card_title, icon_badge, kv, metric, ring_gauge, stat_tile, usage_bar,
};

/// 可选的刷新间隔。
static INTERVALS: [(u32, &str); 3] = [(1, "1 秒"), (2, "2 秒"), (5, "5 秒")];

/// 应用根布局。
pub fn draw(app: &mut HwApp, ui: &mut Ui<'_>) {
    let theme = ui.theme();
    ui.row().fill().children(|ui| {
        sidebar(app, ui, &theme);
        let _ = ui.container(Style::column().w(1.0).h_fill().bg(theme.border));
        content(app, ui, &theme);
    });
}

/// 左侧导航栏。
fn sidebar(app: &mut HwApp, ui: &mut Ui<'_>, t: &Theme) {
    ui.column()
        .w(224)
        .h_fill()
        .p(14)
        .gap(2)
        .bg(t.surface)
        .children(|ui| {
            ui.row()
                .gap(10)
                .items_center()
                .px(6)
                .pt(4)
                .pb(16)
                .children(|ui| {
                    icon_badge(ui, t, IconName::Cpu, t.accent, 34.0);
                    ui.column().gap(1).children(|ui| {
                        ui.text("系统硬件信息").font_semibold().text_size(15.0);
                        ui.text("HARDWARE INFO")
                            .text_size(9.5)
                            .text_color(t.muted_foreground);
                    });
                });

            // 两种界面形态的切换：只看基本信息，或看实时监控。
            // 停在「关于」时两个形态都不高亮，点任一个回到对应形态的页面。
            ui.row().w_fill().gap(6).pb(10).children(|ui| {
                let on_about = app.tab == Tab::About;
                for mode in [ViewMode::Basic, ViewMode::Monitor] {
                    let button = ui.button(mode.title()).small().w_fill();
                    if app.mode == mode && !on_about {
                        let _ = button.primary();
                    } else if button.ghost().clicked() {
                        app.set_mode(mode);
                    }
                }
            });

            match app.mode {
                ViewMode::Basic => {
                    ui.sidebar_label("静态信息");
                    let tab = Tab::Basic;
                    ui.sidebar_item(&mut app.tab, tab, tab.title())
                        .icon(tab.icon());
                }
                ViewMode::Monitor => {
                    ui.sidebar_label("实时监控");
                    for tab in Tab::MONITOR {
                        ui.sidebar_item(&mut app.tab, tab, tab.title())
                            .icon(tab.icon());
                    }
                }
            }

            ui.spacer();

            ui.column()
                .gap(5)
                .p(10)
                .bg(t.muted)
                .rounded(t.radius_sm)
                .children(|ui| match app.mode {
                    ViewMode::Basic => {
                        ui.row().gap(6).items_center().children(|ui| {
                            let _ = ui.canvas(8.0, 8.0).paint(move |p| {
                                p.rounded(cpui::Rect::new(1.0, 1.0, 6.0, 6.0), 3.0, t.accent);
                            });
                            ui.text(match app.tab {
                                Tab::About => "关于",
                                _ => "仅基本信息",
                            })
                            .text_sm()
                            .font_medium();
                        });
                        version_row(
                            app,
                            ui,
                            t,
                            format!("静态数据 · v{}", env!("CARGO_PKG_VERSION")),
                        );
                    }
                    ViewMode::Monitor => {
                        ui.row().gap(6).items_center().children(|ui| {
                            let color = if app.paused { t.warning } else { t.success };
                            let _ = ui.canvas(8.0, 8.0).paint(move |p| {
                                p.rounded(cpui::Rect::new(1.0, 1.0, 6.0, 6.0), 3.0, color);
                            });
                            ui.text(if app.paused {
                                "已暂停"
                            } else {
                                "自动刷新中"
                            })
                            .text_sm()
                            .font_medium();
                        });
                        version_row(
                            app,
                            ui,
                            t,
                            format!("每 {} 秒更新 · v{}", app.interval, env!("CARGO_PKG_VERSION")),
                        );
                    }
                });
        });
}

/// 状态卡片里的版本行：版本号后面放一个小问号，点了进入「关于」页。
///
/// 「关于」不属于任一形态，放在这里不占导航位；已经在关于页时问号高亮，
/// 再点一次回到进入前的页面。
fn version_row(app: &mut HwApp, ui: &mut Ui<'_>, t: &Theme, text: String) {
    ui.row().w_fill().items_center().gap(4).children(|ui| {
        ui.text(text).text_sm().text_color(t.muted_foreground);
        ui.spacer();
        let on_about = app.tab == Tab::About;
        let button = ui
            .button("关于")
            .icon(IconName::Help)
            .small()
            .icon_only()
            .tooltip("关于");
        let clicked = if on_about {
            button.primary().clicked()
        } else {
            button.ghost().clicked()
        };
        if clicked {
            if on_about {
                app.set_mode(app.mode);
            } else {
                app.tab = Tab::About;
            }
        }
    });
}

/// 右侧内容区：标题栏 + 可滚动页面。
fn content(app: &mut HwApp, ui: &mut Ui<'_>, t: &Theme) {
    ui.column().fill().p(22).gap(16).children(|ui| {
        header(app, ui, t);
        let tab = app.tab;
        ui.scroll()
            .w_fill()
            .h_fill()
            .gap(16)
            .children(|ui| match tab {
                Tab::Overview => overview(app, ui, t),
                Tab::Basic => basic_page(app, ui, t),
                Tab::Hardware => hardware_page(app, ui, t),
                Tab::Cpu => cpu_page(app, ui, t),
                Tab::Memory => memory_page(app, ui, t),
                Tab::Storage => storage_page(app, ui, t),
                Tab::Network => network_page(app, ui, t),
                Tab::System => system_page(app, ui, t),
                Tab::About => about_page(app, ui, t),
            });
    });
}

/// 页面标题与实时控制。
fn header(app: &mut HwApp, ui: &mut Ui<'_>, t: &Theme) {
    ui.row()
        .w_fill()
        .justify_between()
        .items_end()
        .gap(16)
        .children(|ui| {
            ui.column().gap(4).children(|ui| {
                ui.text(app.tab.title()).text_size(23.0).font_semibold();
                ui.text(app.tab.subtitle())
                    .text_sm()
                    .text_color(t.muted_foreground);
            });

            ui.row().gap(8).items_center().children(|ui| {
                // 基本信息页支持把整页内容复制到剪贴板或导出成文本文件。
                if app.mode == ViewMode::Basic && app.tab == Tab::Basic {
                    if ui.button("复制").icon(IconName::Copy).small().clicked() {
                        let text = BasicInfo::collect(app).to_text();
                        ui.copy_text(text);
                        ui.toast("已复制基本信息")
                            .icon(IconName::ClipboardCheck)
                            .success();
                    }
                    if ui.button("导出").icon(IconName::Download).small().clicked() {
                        let text = BasicInfo::collect(app).to_text();
                        app.pending_export = Some(text);
                        ui.show_file_dialog(
                            "export-basic",
                            FileDialog::save_file()
                                .title("导出硬件信息")
                                .file_name(export_file_name(app))
                                .filter("文本文件", &["txt"]),
                        );
                    }
                }
                // 刷新节奏只对监控页面有意义，「关于」是静态页面不显示。
                if app.mode == ViewMode::Monitor && app.tab != Tab::About {
                    if app.paused {
                        let _ = ui.badge("已暂停").warning();
                    } else {
                        let _ = ui.badge("实时").success();
                    }
                    let _ = ui.select(&mut app.interval, &INTERVALS).small().w(92);
                    let pause_label = if app.paused { "继续" } else { "暂停" };
                    let pause_icon = if app.paused {
                        IconName::Play
                    } else {
                        IconName::Pause
                    };
                    if ui.button(pause_label).icon(pause_icon).small().clicked() {
                        app.paused = !app.paused;
                    }
                    if ui
                        .button("立即刷新")
                        .icon(IconName::Refresh)
                        .small()
                        .clicked()
                    {
                        app.force_refresh = true;
                    }
                }
            });

            // 保存对话框是异步的，结果在之后的某一帧才回来。
            if let Some(path) = ui
                .file_dialog_result("export-basic")
                .and_then(|paths| paths.first().cloned())
            {
                if let Some(text) = app.pending_export.take() {
                    match std::fs::write(&path, with_bom(&text)) {
                        Ok(()) => {
                            ui.toast(format!("已导出到 {}", path.display()))
                                .icon(IconName::FileText)
                                .success();
                        }
                        Err(error) => {
                            ui.toast(format!("导出失败：{error}")).danger();
                        }
                    }
                }
            }
        });
}

// ---------------------------------------------------------------- 概览

fn overview(app: &mut HwApp, ui: &mut Ui<'_>, t: &Theme) {
    let cpu = app.cpu_usage() as f64 / 100.0;
    let mem = frac(app.mem_used(), app.mem_total());
    let (disk_total, disk_free) = app.disk_totals();
    let disk = frac(disk_total.saturating_sub(disk_free), disk_total);
    let (rx, tx) = app.net_totals();
    let (logical, freq) = (app.logical_cores(), app.frequency_mhz());

    ui.grid_cols(4).w_fill().gap(14).children(|ui| {
        stat_tile(
            ui,
            t,
            IconName::Cpu,
            t.accent,
            "处理器",
            fmt_percent(cpu),
            format!("{logical} 线程 · {}", fmt_freq(freq)),
            Some(cpu),
        );
        stat_tile(
            ui,
            t,
            IconName::Layers,
            t.success,
            "内存",
            fmt_percent(mem),
            format!(
                "已用 {} / {}",
                fmt_bytes(app.mem_used()),
                fmt_bytes(app.mem_total())
            ),
            Some(mem),
        );
        stat_tile(
            ui,
            t,
            IconName::HardDrive,
            t.warning,
            "存储",
            if disk_total == 0 {
                "—".to_string()
            } else {
                fmt_percent(disk)
            },
            if disk_total == 0 {
                "未检测到磁盘".to_string()
            } else {
                format!("可用 {} / {}", fmt_bytes(disk_free), fmt_bytes(disk_total))
            },
            Some(disk),
        );
        stat_tile(
            ui,
            t,
            IconName::Wifi,
            t.accent_hover,
            "网络",
            fmt_rate(app.rx_rate + app.tx_rate),
            format!("累计 ↓{}  ↑{}", fmt_bytes(rx), fmt_bytes(tx)),
            None,
        );
    });

    ui.row().w_fill().gap(14).items_stretch().children(|ui| {
        ui.card().w(Sizing::FILL).children(|ui| {
            card_title(ui, t, IconName::Zap, t.accent, "处理器负载", "近 2 分钟");
            area_chart(
                ui,
                &app.cpu_history,
                100.0,
                t.accent,
                208.0,
                format!("当前 {}", fmt_percent(cpu)),
            );
            ui.row().w_fill().justify_between().children(|ui| {
                ui.text("总体使用率 · 每秒采样")
                    .text_sm()
                    .text_color(t.muted_foreground);
                ui.text(format!("{logical} 个逻辑核心"))
                    .text_sm()
                    .text_color(t.muted_foreground);
            });
        });

        ui.card().w(332).children(|ui| {
            card_title(ui, t, IconName::Layers, t.success, "内存使用", "实时");
            ui.row().w_fill().justify_center().children(|ui| {
                ring_gauge(
                    ui,
                    mem,
                    load_color(t, mem),
                    168.0,
                    fmt_percent(mem),
                    "已使用".to_string(),
                );
            });
            kv(ui, t, "总容量", fmt_bytes(app.mem_total()));
            kv(ui, t, "已使用", fmt_bytes(app.mem_used()));
            kv(ui, t, "可用", fmt_bytes(app.mem_available()));
        });
    });

    ui.row().w_fill().gap(14).items_stretch().children(|ui| {
        ui.card().w(Sizing::FILL).children(|ui| {
            card_title(ui, t, IconName::Server, t.accent, "系统概要", "");
            kv(ui, t, "操作系统", app.info.os_name.clone());
            kv(ui, t, "主机名", app.info.host.clone());
            kv(ui, t, "架构", app.info.arch.clone());
            kv(ui, t, "运行时长", fmt_uptime(app.uptime));
        });
        ui.card().w(Sizing::FILL).children(|ui| {
            card_title(ui, t, IconName::ArrowDown, t.success, "网络吞吐", "实时");
            ui.row().w_fill().gap(20).children(|ui| {
                metric(ui, t, "下载", fmt_rate(app.rx_rate));
                metric(ui, t, "上传", fmt_rate(app.tx_rate));
                metric(ui, t, "累计接收", fmt_bytes(rx));
            });
            area_chart(
                ui,
                &app.rx_history,
                chart_max(&app.rx_history, &app.tx_history),
                t.success,
                96.0,
                "下载速率".to_string(),
            );
        });
    });
}

// ---------------------------------------------------------------- 基本信息

/// 内存条明细缺失时的说明；Linux 上的具体原因由下方的授权按钮一行讲清楚。
const MEMORY_EMPTY_HINT: &str = if cfg!(target_os = "macos") {
    "未读取到板载内存明细，仅显示总容量"
} else {
    "未读取到内存条明细，仅显示总容量"
};

/// 型号级明细完全取不到时的兜底说明；macOS 没有 DMI，不能提它。
const SUMMARY_FALLBACK_HINT: &str = if cfg!(target_os = "macos") {
    "型号级信息暂不可用，已回退到 sysinfo"
} else {
    "型号级信息暂不可用，已回退到 sysinfo 与 DMI"
};

fn basic_page(app: &mut HwApp, ui: &mut Ui<'_>, t: &Theme) {
    let info = BasicInfo::collect(app);

    // 重新读取成功后给一次提示，免得「点了没反应」。
    if let Some(notice) = app.memory_notice.take() {
        ui.toast(notice).success();
    }

    // ---- 整机抬头 ----
    ui.card().children(|ui| {
        ui.row().w_fill().items_center().gap(14).children(|ui| {
            icon_badge(ui, t, IconName::Laptop, t.accent, 46.0);
            ui.column().w(Sizing::FILL).gap(3).children(|ui| {
                ui.text(info.machine.clone())
                    .text_size(18.0)
                    .font_semibold()
                    .truncate();
                ui.text(info.subtitle.clone())
                    .text_sm()
                    .text_color(t.muted_foreground)
                    .truncate();
            });
            if let Some(gpu) = &info.gpu {
                // 徽标与显卡名放在同一行里居中对齐；否则整列两行文本相对于徽标
                // 垂直居中时，第一行会显得比徽标高半行。
                ui.column().w(300).items_end().gap(2).children(|ui| {
                    ui.row().max_w(300).items_center().gap(8).children(|ui| {
                        let _ = ui.badge(gpu.badge()).primary();
                        ui.text(gpu.name.clone()).text_sm().font_medium().truncate();
                    });
                    ui.text(gpu.memory_text())
                        .text_sm()
                        .text_color(t.muted_foreground);
                });
            }
        });
    });

    if app.summary_loading {
        ui.card().children(|ui| {
            ui.row().items_center().gap(10).children(|ui| {
                icon_badge(ui, t, IconName::Info, t.accent, 28.0);
                ui.text("正在读取整机型号、内存条与显示设备…")
                    .text_sm()
                    .text_color(t.muted_foreground);
            });
        });
    } else if app.summary.is_none() {
        ui.card().children(|ui| {
            ui.text(SUMMARY_FALLBACK_HINT)
                .text_sm()
                .text_color(t.muted_foreground);
        });
    }

    // ---- 基本硬件表 ----
    ui.card().children(|ui| {
        card_title(ui, t, IconName::ListTree, t.accent, "基本硬件展示", "");
        for (index, row) in info.rows.iter().enumerate() {
            if index > 0 {
                ui.separator();
            }
            let icon = BasicInfo::row_icon(row.label);
            let color = row_color(row.label, t);
            spec_row(ui, t, icon, color, row.label, &row.value, &row.detail);
        }
    });

    // ---- 内存条与物理磁盘 ----
    ui.row().w_fill().gap(14).items_stretch().children(|ui| {
        ui.card().w(Sizing::FILL).children(|ui| {
            card_title(
                ui,
                t,
                IconName::Layers,
                t.success,
                MEMORY_TITLE,
                &format!("{} 条", info.memory_slots.len()),
            );
            let empty = info.memory_slots.is_empty();
            if empty {
                ui.text(MEMORY_EMPTY_HINT)
                    .text_sm()
                    .text_color(t.muted_foreground);
            } else {
                for (index, (label, slot)) in info.memory_slots.iter().enumerate() {
                    if index > 0 {
                        ui.separator();
                    }
                    ui.column().gap(2).children(|ui| {
                        ui.text(label.clone())
                            .font_medium()
                            .text_size(13.0)
                            .truncate();
                        ui.text(slot.clone())
                            .text_sm()
                            .text_color(t.muted_foreground)
                            .truncate();
                    });
                }
            }

            // Linux：SMBIOS 表只有 root 读得到，所以按钮既是授权入口，
            // 也是「换过内存条后重读」的入口（重读会覆盖旧缓存）。
            #[cfg(target_os = "linux")]
            {
                ui.separator();
                if app.memory_elevating {
                    ui.text("等待系统授权…")
                        .text_sm()
                        .text_color(t.muted_foreground);
                } else {
                    let needs_auth = crate::linux::needs_permission();
                    ui.row().gap(10).items_center().children(|ui| {
                        let label = if needs_auth {
                            "授权读取"
                        } else {
                            "重新读取"
                        };
                        if ui.button(label).small().icon(IconName::Refresh).clicked() {
                            app.request_memory_permission();
                        }
                        ui.text(if needs_auth {
                            "需要授权读取固件里的内存条信息"
                        } else {
                            "硬件变动后点这里刷新"
                        })
                        .text_sm()
                        .text_color(t.muted_foreground);
                    });
                }
                if let Some(error) = &app.memory_error {
                    ui.text(error.clone()).text_sm().text_color(t.warning);
                }
            }
        });

        ui.card().w(Sizing::FILL).children(|ui| {
            card_title(
                ui,
                t,
                IconName::HardDrive,
                t.warning,
                "存储设备",
                &format!("{} 块", info.storage.len()),
            );
            if info.storage.is_empty() {
                ui.text("未检测到磁盘")
                    .text_sm()
                    .text_color(t.muted_foreground);
                return;
            }
            for (index, (model, detail)) in info.storage.iter().enumerate() {
                if index > 0 {
                    ui.separator();
                }
                ui.column().gap(2).children(|ui| {
                    ui.text(model.clone())
                        .font_medium()
                        .text_size(13.0)
                        .truncate();
                    ui.text(detail.clone())
                        .text_sm()
                        .text_color(t.muted_foreground)
                        .truncate();
                });
            }
        });
    });

    // ---- 显示器与音频设备 ----
    ui.row().w_fill().gap(14).items_stretch().children(|ui| {
        ui.card().w(Sizing::FILL).children(|ui| {
            card_title(
                ui,
                t,
                IconName::Monitor,
                t.accent,
                "显示器",
                &format!("{} 台", info.monitors.len()),
            );
            if info.monitors.is_empty() {
                ui.text("未读取到显示器信息（固件未提供 EDID）")
                    .text_sm()
                    .text_color(t.muted_foreground);
                return;
            }
            for (index, monitor) in info.monitors.iter().enumerate() {
                if index > 0 {
                    ui.separator();
                }
                ui.text(monitor.label.clone())
                    .font_medium()
                    .text_size(13.0)
                    .truncate();
                ui.grid_cols(2).w_fill().gap(10).children(|ui| {
                    for (key, value) in &monitor.details {
                        kv(ui, t, key, value);
                    }
                });
            }
        });

        ui.card().w(Sizing::FILL).children(|ui| {
            card_title(
                ui,
                t,
                IconName::Volume,
                t.accent,
                "音频设备",
                &format!("{} 个", info.sounds.len()),
            );
            if info.sounds.is_empty() {
                ui.text("未读取到音频设备")
                    .text_sm()
                    .text_color(t.muted_foreground);
                return;
            }
            for (index, (name, vendor)) in info.sounds.iter().enumerate() {
                if index > 0 {
                    ui.separator();
                }
                ui.column().gap(2).children(|ui| {
                    ui.text(name.clone()).text_size(12.5).truncate();
                    if !vendor.is_empty() {
                        ui.text(vendor.clone())
                            .text_sm()
                            .text_color(t.muted_foreground)
                            .truncate();
                    }
                });
            }
        });
    });

    // ---- 网络适配器 ----
    ui.card().w(Sizing::FILL).children(|ui| {
        card_title(
            ui,
            t,
            IconName::Wifi,
            t.accent_hover,
            "网络适配器",
            &format!("{} 个", info.nets.len()),
        );
        if info.nets.is_empty() {
            ui.text("未读取到网卡信息")
                .text_sm()
                .text_color(t.muted_foreground);
            return;
        }
        for (index, net) in info.nets.iter().enumerate() {
            if index > 0 {
                ui.separator();
            }
            ui.text(net.label.clone())
                .font_medium()
                .text_size(13.0)
                .truncate();
            ui.grid_cols(2).w_fill().gap(10).children(|ui| {
                for (key, value) in &net.details {
                    kv(ui, t, key, value);
                }
            });
        }
    });

    // ---- 主板固件与电池 ----
    ui.row().w_fill().gap(14).items_stretch().children(|ui| {
        ui.card().w(Sizing::FILL).children(|ui| {
            card_title(ui, t, IconName::Server, t.accent, "主板与固件", "");
            if info.firmware.is_empty() {
                ui.text("当前平台未提供主板与固件信息")
                    .text_sm()
                    .text_color(t.muted_foreground);
                return;
            }
            ui.grid_cols(2).w_fill().gap(10).children(|ui| {
                for (key, value) in &info.firmware {
                    kv(ui, t, key, value);
                }
            });
        });

        ui.card().w(Sizing::FILL).children(|ui| {
            card_title(ui, t, IconName::Battery, t.warning, "电池", "");
            let Some(battery) = &info.battery else {
                ui.text("未检测到电池（台式机或固件未上报）")
                    .text_sm()
                    .text_color(t.muted_foreground);
                return;
            };
            let fraction = battery.fraction();
            ui.row()
                .w_fill()
                .items_center()
                .justify_between()
                .children(|ui| {
                    ui.text(format!("{}%", battery.charge))
                        .text_size(22.0)
                        .font_semibold();
                    ui.text(battery.state())
                        .text_sm()
                        .text_color(if battery.on_ac { t.success } else { t.warning });
                });
            usage_bar(ui, fraction, load_color(t, fraction), 8.0);
            kv(
                ui,
                t,
                "满充容量",
                battery.full.clone().unwrap_or_else(|| "—".to_string()),
            );
            kv(
                ui,
                t,
                "循环次数",
                battery.cycles.clone().unwrap_or_else(|| "—".to_string()),
            );
            kv(
                ui,
                t,
                "损耗",
                battery.wear.clone().unwrap_or_else(|| "—".to_string()),
            );
        });
    });
}

/// 导出文件名：型号里的空格等字符换成短横线，保证在 Windows 上可用。
fn export_file_name(app: &HwApp) -> String {
    let base = app
        .summary
        .as_ref()
        .map(|summary| summary.machine())
        .unwrap_or_else(|| "硬件信息".to_string());
    let safe: String = base
        .chars()
        .map(|character| {
            if character.is_alphanumeric() || matches!(character, '-' | '_') {
                character
            } else {
                '-'
            }
        })
        .collect();
    let safe = safe.trim_matches('-');
    if safe.is_empty() {
        "硬件信息.txt".to_string()
    } else {
        format!("硬件信息-{safe}.txt")
    }
}

/// 记事本等工具按 UTF-8 打开中文需要 BOM。
fn with_bom(text: &str) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(text.len() + 3);
    bytes.extend_from_slice(&[0xEF, 0xBB, 0xBF]);
    bytes.extend_from_slice(text.as_bytes());
    bytes
}

fn row_color(label: &str, t: &Theme) -> Color {
    match label {
        "系统" | "内存" => t.success,
        "主硬盘" | "主显卡" | "电池" => t.warning,
        "显示器" | "网卡" => t.accent_hover,
        _ => t.accent,
    }
}

/// 一条规格行：图标、名称、主要型号，右侧补充参数。
fn spec_row(
    ui: &mut Ui<'_>,
    t: &Theme,
    icon: IconName,
    color: Color,
    label: &str,
    value: &str,
    detail: &str,
) {
    ui.row().w_fill().items_center().gap(12).children(|ui| {
        icon_badge(ui, t, icon, color, 30.0);
        ui.text(label)
            .text_size(12.5)
            .text_color(t.muted_foreground)
            .w(52);
        ui.text(value)
            .font_medium()
            .text_size(13.0)
            .w_fill()
            .truncate();
        if !detail.is_empty() {
            ui.text(detail)
                .text_sm()
                .text_color(t.muted_foreground)
                .w(280)
                .text_align(Align::End)
                .truncate();
        }
    });
}

// ---------------------------------------------------------------- 全部硬件

fn hardware_page(app: &mut HwApp, ui: &mut Ui<'_>, t: &Theme) {
    let logical = app.logical_cores();
    let physical = app.info.physical_cores;
    let freq = app.frequency_mhz();
    let brand = app.info.cpu_brand.clone();
    let vendor = app.info.cpu_vendor.clone();
    let arch = app.info.arch.clone();
    let mem_total = app.mem_total();
    let mem_used = app.mem_used();
    let mem_avail = app.mem_available();
    let mem_fraction = frac(mem_used, mem_total);
    let swap_total = app.swap_total();
    let swap_used = app.swap_used();

    let disks = disk_rows(app);
    let nets = net_rows(app);
    let gpus: Vec<(String, String, String, Option<f32>, String)> = app
        .gpus
        .iter()
        .map(|gpu| {
            let memory = match (gpu.used_memory, gpu.total_memory) {
                (Some(used), Some(total)) => format!("{} / {}", fmt_bytes(used), fmt_bytes(total)),
                (_, Some(total)) => fmt_bytes(total),
                _ => "—".to_string(),
            };
            (
                gpu.vendor.clone(),
                gpu.model.clone(),
                memory,
                gpu.usage,
                gpu.pci.clone(),
            )
        })
        .collect();

    let mut dmi_rows: Vec<(&'static str, String)> = Vec::new();
    if let Some(dmi) = &app.dmi {
        for (key, value) in [
            ("系统厂商", &dmi.system_vendor),
            ("产品型号", &dmi.product_name),
            ("产品系列", &dmi.product_family),
            ("主板厂商", &dmi.board_vendor),
            ("主板型号", &dmi.board_name),
            ("主板版本", &dmi.board_version),
            ("BIOS 厂商", &dmi.bios_vendor),
            ("BIOS 版本", &dmi.bios_version),
            ("BIOS 日期", &dmi.bios_date),
        ] {
            if let Some(value) = value {
                dmi_rows.push((key, value.clone()));
            }
        }
    }

    let host = app.info.host.clone();
    let os_name = app.info.os_name.clone();
    let os_version = app.info.os_version.clone();
    let long_os = app.info.long_os.clone();
    let kernel = app.info.kernel.clone();
    let uptime = app.uptime;
    let boot_time = app.info.boot_time;

    ui.card().children(|ui| {
        ui.row().w_fill().justify_between().children(|ui| {
            metric(ui, t, "处理器", format!("{logical} 线程"));
            metric(ui, t, "图形处理器", format!("{} 个", gpus.len()));
            metric(ui, t, "存储设备", format!("{} 块", disks.len()));
            metric(ui, t, "网络适配器", format!("{} 个", nets.len()));
            metric(ui, t, "物理内存", fmt_bytes(mem_total));
        });
    });

    ui.card().children(|ui| {
        card_title(ui, t, IconName::Cpu, t.accent, "处理器", "1 颗");
        let physical_text = if physical == 0 {
            "—".to_string()
        } else {
            physical.to_string()
        };
        device_entry(
            ui,
            t,
            IconName::Cpu,
            t.accent,
            &brand,
            &format!("{} · {}", vendor, arch),
            &fmt_freq(freq),
            &format!("{logical} 线程 · {physical_text} 物理核"),
            None,
        );
    });

    ui.card().children(|ui| {
        let note = format!("已用 {}", fmt_percent(mem_fraction));
        card_title(ui, t, IconName::Layers, t.success, "内存", &note);
        device_entry(
            ui,
            t,
            IconName::Layers,
            t.success,
            "物理内存",
            &format!(
                "总容量 {} · 可用 {}",
                fmt_bytes(mem_total),
                fmt_bytes(mem_avail)
            ),
            &fmt_percent(mem_fraction),
            &format!("已用 {}", fmt_bytes(mem_used)),
            Some(mem_fraction),
        );
        if swap_total > 0 {
            let swap_fraction = frac(swap_used, swap_total);
            device_entry(
                ui,
                t,
                IconName::Database,
                t.warning,
                "交换分区",
                &format!("总容量 {}", fmt_bytes(swap_total)),
                &fmt_percent(swap_fraction),
                &format!("已用 {}", fmt_bytes(swap_used)),
                Some(swap_fraction),
            );
        }
    });

    ui.card().children(|ui| {
        let note = format!("{} 个", gpus.len());
        card_title(ui, t, IconName::Monitor, t.warning, "图形处理器", &note);
        if gpus.is_empty() {
            ui.text("未检测到 GPU，或在当前平台不可读取")
                .text_sm()
                .text_color(t.muted_foreground);
            return;
        }
        for (vendor, model, memory, usage, pci) in &gpus {
            let usage_text = usage
                .map(|value| format!("使用率 {}", fmt_percent(value as f64 / 100.0)))
                .unwrap_or_else(|| "—".to_string());
            device_entry(
                ui,
                t,
                IconName::Monitor,
                t.warning,
                model,
                &format!("{} · PCI {}", vendor, pci),
                &format!("显存 {memory}"),
                &usage_text,
                None,
            );
        }
    });

    ui.card().children(|ui| {
        let note = format!("{} 块", disks.len());
        card_title(ui, t, IconName::HardDrive, t.warning, "存储设备", &note);
        if disks.is_empty() {
            ui.text("未检测到磁盘")
                .text_sm()
                .text_color(t.muted_foreground);
            return;
        }
        for row in &disks {
            let mut subtitle = format!("{} · {} · {}", row.name, row.file_system, row.kind);
            if row.removable {
                subtitle.push_str(" · 可移动");
            }
            let used = frac(row.total.saturating_sub(row.available), row.total);
            device_entry(
                ui,
                t,
                IconName::HardDrive,
                t.warning,
                &row.mount,
                &subtitle,
                &fmt_bytes(row.total),
                &format!("可用 {}", fmt_bytes(row.available)),
                Some(used),
            );
        }
    });

    ui.card().children(|ui| {
        let note = format!("{} 个", nets.len());
        card_title(ui, t, IconName::Wifi, t.accent_hover, "网络适配器", &note);
        if nets.is_empty() {
            ui.text("未检测到网络接口")
                .text_sm()
                .text_color(t.muted_foreground);
            return;
        }
        for row in &nets {
            let color = if row.up {
                t.success
            } else {
                t.muted_foreground
            };
            device_entry(
                ui,
                t,
                IconName::Wifi,
                color,
                &row.name,
                &format!("{} · {}", row.ip, row.mac),
                &row.state,
                &format!("↓ {}  ↑ {}", fmt_rate(row.rx_rate), fmt_rate(row.tx_rate)),
                None,
            );
        }
    });

    ui.card().children(|ui| {
        card_title(ui, t, IconName::Server, t.accent, "主板与固件", "");
        if dmi_rows.is_empty() {
            ui.text("当前平台未提供 DMI/SMBIOS 信息")
                .text_sm()
                .text_color(t.muted_foreground);
            return;
        }
        ui.grid_cols(2).w_fill().gap(10).children(|ui| {
            for (key, value) in &dmi_rows {
                kv(ui, t, key, value);
            }
        });
    });

    ui.card().children(|ui| {
        card_title(ui, t, IconName::Info, t.success, "主机与系统", "");
        ui.grid_cols(2).w_fill().gap(10).children(|ui| {
            kv(ui, t, "主机名", host);
            kv(ui, t, "操作系统", os_name);
            kv(ui, t, "版本", os_version);
            kv(ui, t, "完整名称", long_os);
            kv(ui, t, "内核", kernel);
            kv(ui, t, "运行时长", fmt_uptime(uptime));
            kv(
                ui,
                t,
                "启动时间",
                if boot_time == 0 {
                    "—".to_string()
                } else {
                    fmt_unix_utc(boot_time)
                },
            );
        });
    });
}

// ---------------------------------------------------------------- 处理器

fn cpu_page(app: &mut HwApp, ui: &mut Ui<'_>, t: &Theme) {
    let usage = app.cpu_usage();
    let logical = app.logical_cores();
    let physical = app.info.physical_cores;
    let freq = app.frequency_mhz();
    let brand = app.info.cpu_brand.clone();
    let vendor = app.info.cpu_vendor.clone();
    ui.card().children(|ui| {
        ui.row().w_fill().gap(14).items_center().children(|ui| {
            icon_badge(ui, t, IconName::Cpu, t.accent, 46.0);
            ui.column().w(Sizing::FILL).gap(2).children(|ui| {
                ui.text(brand).text_size(16.0).font_semibold().truncate();
                ui.text(format!("{} · {}", vendor, app.info.arch))
                    .text_sm()
                    .text_color(t.muted_foreground)
                    .truncate();
            });
            metric(ui, t, "当前使用率", fmt_percent(usage as f64 / 100.0));
            metric(ui, t, "逻辑核心", fmt_uint(logical as u64));
            metric(
                ui,
                t,
                "物理核心",
                if physical == 0 {
                    "—".to_string()
                } else {
                    fmt_uint(physical as u64)
                },
            );
            metric(ui, t, "基准频率", fmt_freq(freq));
        });
    });

    ui.card().children(|ui| {
        card_title(ui, t, IconName::Zap, t.accent, "使用率曲线", "近 2 分钟");
        area_chart(
            ui,
            &app.cpu_history,
            100.0,
            t.accent,
            190.0,
            format!("当前 {}", fmt_percent(usage as f64 / 100.0)),
        );
    });

    let cores: Vec<(usize, f32)> = app
        .sys
        .cpus()
        .iter()
        .enumerate()
        .map(|(i, c)| (i, c.usage()))
        .collect();

    ui.card().children(|ui| {
        card_title(ui, t, IconName::Layers, t.success, "各核心负载", "");
        ui.grid_cols(4).w_fill().gap(10).children(|ui| {
            for (index, load) in cores {
                let fraction = (load as f64 / 100.0).clamp(0.0, 1.0);
                let color = load_color(t, fraction);
                ui.column()
                    .w_fill()
                    .gap(6)
                    .p(10)
                    .bg(t.muted)
                    .rounded(t.radius_sm)
                    .children(|ui| {
                        ui.row().w_fill().justify_between().children(|ui| {
                            ui.text(format!("核心 {}", index + 1))
                                .text_sm()
                                .font_medium();
                            ui.text(format!("{load:.0}%")).text_sm().text_color(color);
                        });
                        usage_bar(ui, fraction, color, 5.0);
                    });
            }
        });
    });
}

// ---------------------------------------------------------------- 内存

fn memory_page(app: &mut HwApp, ui: &mut Ui<'_>, t: &Theme) {
    let total = app.mem_total();
    let used = app.mem_used();
    let available = app.mem_available();
    let swap_total = app.swap_total();
    let swap_used = app.swap_used();
    let fraction = frac(used, total);

    ui.card().children(|ui| {
        card_title(ui, t, IconName::Layers, t.success, "物理内存", "实时");
        ui.row().w_fill().gap(28).items_center().children(|ui| {
            ring_gauge(
                ui,
                fraction,
                load_color(t, fraction),
                176.0,
                fmt_percent(fraction),
                "已使用".to_string(),
            );
            ui.column().w(Sizing::FILL).gap(10).children(|ui| {
                kv(ui, t, "总容量", fmt_bytes(total));
                kv(ui, t, "已使用", fmt_bytes(used));
                kv(ui, t, "可用", fmt_bytes(available));
                usage_bar(ui, fraction, load_color(t, fraction), 8.0);
            });
        });
    });

    ui.card().children(|ui| {
        card_title(ui, t, IconName::Zap, t.accent, "内存使用率", "近 2 分钟");
        area_chart(
            ui,
            &app.mem_history,
            100.0,
            t.success,
            180.0,
            format!("当前 {}", fmt_percent(fraction)),
        );
    });

    ui.card().children(|ui| {
        card_title(ui, t, IconName::Database, t.warning, "交换分区", "");
        if swap_total == 0 {
            ui.text("当前系统未启用交换分区")
                .text_sm()
                .text_color(t.muted_foreground);
        } else {
            let swap_fraction = frac(swap_used, swap_total);
            ui.row().w_fill().justify_between().children(|ui| {
                ui.text(format!(
                    "已用 {} / {}",
                    fmt_bytes(swap_used),
                    fmt_bytes(swap_total)
                ))
                .text_sm();
                ui.text(fmt_percent(swap_fraction))
                    .text_sm()
                    .text_color(load_color(t, swap_fraction));
            });
            usage_bar(ui, swap_fraction, load_color(t, swap_fraction), 8.0);
        }
    });
}

// ---------------------------------------------------------------- 存储

struct DiskRow {
    mount: String,
    name: String,
    file_system: String,
    kind: String,
    total: u64,
    available: u64,
    removable: bool,
}

/// 把磁盘数据整理成可渲染的拥有型行。
fn disk_rows(app: &HwApp) -> Vec<DiskRow> {
    app.disks()
        .iter()
        .map(|d| DiskRow {
            mount: d.mount_point().display().to_string(),
            name: d.name().to_string_lossy().to_string(),
            file_system: d.file_system().to_string_lossy().to_string(),
            kind: disk_kind(&d.kind()).to_string(),
            total: d.total_space(),
            available: d.available_space(),
            removable: d.is_removable(),
        })
        .collect()
}

fn storage_page(app: &mut HwApp, ui: &mut Ui<'_>, t: &Theme) {
    let rows = disk_rows(app);
    let (total, free) = app.disk_totals();

    ui.grid_cols(3).w_fill().gap(14).children(|ui| {
        stat_tile(
            ui,
            t,
            IconName::HardDrive,
            t.warning,
            "磁盘数量",
            fmt_uint(rows.len() as u64),
            "已去除重复挂载点".to_string(),
            None,
        );
        stat_tile(
            ui,
            t,
            IconName::Database,
            t.accent,
            "总容量",
            fmt_bytes(total),
            "所有本地磁盘".to_string(),
            None,
        );
        stat_tile(
            ui,
            t,
            IconName::Circle,
            t.success,
            "可用空间",
            fmt_bytes(free),
            format!(
                "已用 {}",
                fmt_percent(frac(total.saturating_sub(free), total))
            ),
            Some(1.0 - frac(free, total)),
        );
    });

    if rows.is_empty() {
        ui.card().children(|ui| {
            let _ = ui
                .empty("未检测到磁盘")
                .icon(IconName::HardDrive)
                .description("系统没有报告任何可用的磁盘设备。");
        });
        return;
    }

    ui.card().children(|ui| {
        card_title(ui, t, IconName::HardDrive, t.warning, "磁盘设备", "");
        for (index, row) in rows.iter().enumerate() {
            if index > 0 {
                ui.separator();
            }
            let used_fraction = frac(row.total.saturating_sub(row.available), row.total);
            let color = load_color(t, used_fraction);
            ui.column().gap(8).children(|ui| {
                ui.row().w_fill().items_center().gap(10).children(|ui| {
                    icon_badge(ui, t, IconName::HardDrive, color, 30.0);
                    ui.column().w(Sizing::FILL).gap(1).children(|ui| {
                        ui.text(format!("{}  ·  {}", row.mount, row.file_system))
                            .font_medium()
                            .text_size(13.0)
                            .truncate();
                        let mut detail = format!("{}  ·  {}", row.name, row.kind);
                        if row.removable {
                            detail.push_str("  ·  可移动");
                        }
                        ui.text(detail)
                            .text_sm()
                            .text_color(t.muted_foreground)
                            .truncate();
                    });
                    ui.column().items_end().gap(1).children(|ui| {
                        ui.text(fmt_bytes(row.total))
                            .font_semibold()
                            .text_size(13.0);
                        ui.text(format!("可用 {}", fmt_bytes(row.available)))
                            .text_sm()
                            .text_color(t.muted_foreground);
                    });
                });
                usage_bar(ui, used_fraction, color, 6.0);
            });
        }
    });
}

// ---------------------------------------------------------------- 网络

struct NetRow {
    name: String,
    mac: String,
    ip: String,
    state: String,
    up: bool,
    rx_total: u64,
    tx_total: u64,
    rx_rate: f64,
    tx_rate: f64,
}

/// 把网卡数据整理成可渲染的拥有型行。
fn net_rows(app: &HwApp) -> Vec<NetRow> {
    let dt = app.last_dt.max(0.001);
    app.networks()
        .iter()
        .map(|(name, data)| {
            let state = data.operational_state();
            let up = matches!(state, sysinfo::InterfaceOperationalState::Up);
            NetRow {
                name: name.to_string_lossy().to_string(),
                mac: data.mac_address().to_string(),
                ip: data
                    .ip_networks()
                    .first()
                    .map(|ip| format!("{}/{}", ip.addr, ip.prefix))
                    .unwrap_or_else(|| "—".to_string()),
                state: if up { "已连接" } else { "未连接" }.to_string(),
                up,
                rx_total: data.total_received(),
                tx_total: data.total_transmitted(),
                rx_rate: data.received() as f64 / dt,
                tx_rate: data.transmitted() as f64 / dt,
            }
        })
        .collect()
}

fn network_page(app: &mut HwApp, ui: &mut Ui<'_>, t: &Theme) {
    let rows = net_rows(app);
    let active = rows.iter().filter(|r| r.up).count();
    let (rx, tx) = app.net_totals();

    ui.grid_cols(3).w_fill().gap(14).children(|ui| {
        stat_tile(
            ui,
            t,
            IconName::ArrowDown,
            t.success,
            "下载速率",
            fmt_rate(app.rx_rate),
            format!("累计接收 {}", fmt_bytes(rx)),
            None,
        );
        stat_tile(
            ui,
            t,
            IconName::ArrowUp,
            t.accent,
            "上传速率",
            fmt_rate(app.tx_rate),
            format!("累计发送 {}", fmt_bytes(tx)),
            None,
        );
        stat_tile(
            ui,
            t,
            IconName::Wifi,
            t.accent_hover,
            "网络接口",
            fmt_uint(rows.len() as u64),
            format!("{active} 个已连接"),
            None,
        );
    });

    let max = chart_max(&app.rx_history, &app.tx_history);
    ui.card().children(|ui| {
        card_title(ui, t, IconName::Zap, t.accent, "实时吞吐", "近 2 分钟");
        ui.row().w_fill().gap(20).children(|ui| {
            ui.column().w(Sizing::FILL).gap(4).children(|ui| {
                ui.text(format!("下载  {}", fmt_rate(app.rx_rate)))
                    .text_sm()
                    .text_color(t.success);
                area_chart(ui, &app.rx_history, max, t.success, 120.0, String::new());
            });
            ui.column().w(Sizing::FILL).gap(4).children(|ui| {
                ui.text(format!("上传  {}", fmt_rate(app.tx_rate)))
                    .text_sm()
                    .text_color(t.accent);
                area_chart(ui, &app.tx_history, max, t.accent, 120.0, String::new());
            });
        });
    });

    ui.card().children(|ui| {
        card_title(ui, t, IconName::Wifi, t.accent_hover, "网络接口", "");
        if rows.is_empty() {
            ui.text("未检测到网络接口")
                .text_sm()
                .text_color(t.muted_foreground);
            return;
        }
        for (index, row) in rows.iter().enumerate() {
            if index > 0 {
                ui.separator();
            }
            let color = if row.up {
                t.success
            } else {
                t.muted_foreground
            };
            ui.row().w_fill().items_center().gap(10).children(|ui| {
                icon_badge(ui, t, IconName::Wifi, color, 28.0);
                ui.column().w(Sizing::FILL).gap(1).children(|ui| {
                    ui.row().gap(8).items_center().children(|ui| {
                        ui.text(row.name.clone()).font_medium().text_size(13.0);
                        ui.text(row.state.clone()).text_sm().text_color(color);
                    });
                    ui.text(format!("{}  ·  {}", row.ip, row.mac))
                        .text_sm()
                        .text_color(t.muted_foreground)
                        .truncate();
                });
                ui.column().items_end().gap(1).children(|ui| {
                    ui.text(format!(
                        "↓ {}  ↑ {}",
                        fmt_rate(row.rx_rate),
                        fmt_rate(row.tx_rate)
                    ))
                    .text_sm();
                    ui.text(format!(
                        "累计 {} / {}",
                        fmt_bytes(row.rx_total),
                        fmt_bytes(row.tx_total)
                    ))
                    .text_sm()
                    .text_color(t.muted_foreground);
                });
            });
        }
    });
}

// ---------------------------------------------------------------- 系统

fn system_page(app: &mut HwApp, ui: &mut Ui<'_>, t: &Theme) {
    let load = app
        .load
        .map(|(one, five, fifteen)| format!("{one:.2} / {five:.2} / {fifteen:.2}"))
        .unwrap_or_else(|| "—".to_string());
    let gpus: Vec<(String, String, String, Option<f32>)> = app
        .gpus
        .iter()
        .map(|gpu| {
            let memory = match (gpu.used_memory, gpu.total_memory) {
                (Some(used), Some(total)) => format!("{} / {}", fmt_bytes(used), fmt_bytes(total)),
                (_, Some(total)) => fmt_bytes(total),
                _ => "—".to_string(),
            };
            (gpu.vendor.clone(), gpu.model.clone(), memory, gpu.usage)
        })
        .collect();

    ui.grid_cols(2).w_fill().gap(14).children(|ui| {
        ui.card().children(|ui| {
            card_title(ui, t, IconName::Info, t.accent, "操作系统", "");
            kv(ui, t, "系统", app.info.os_name.clone());
            kv(ui, t, "版本", app.info.os_version.clone());
            kv(ui, t, "完整名称", app.info.long_os.clone());
            kv(ui, t, "内核", app.info.kernel.clone());
            kv(ui, t, "架构", app.info.arch.clone());
        });
        ui.card().children(|ui| {
            card_title(ui, t, IconName::Clock, t.success, "运行状态", "");
            kv(ui, t, "主机名", app.info.host.clone());
            kv(ui, t, "已运行", fmt_uptime(app.uptime));
            kv(
                ui,
                t,
                "启动时间",
                if app.info.boot_time == 0 {
                    "—".to_string()
                } else {
                    fmt_unix_utc(app.info.boot_time)
                },
            );
            kv(ui, t, "平均负载", load);
            kv(ui, t, "线程数", fmt_uint(app.logical_cores() as u64));
        });
    });

    ui.card().children(|ui| {
        card_title(ui, t, IconName::Monitor, t.warning, "图形处理器", "");
        if gpus.is_empty() {
            ui.text("未检测到 GPU，或在当前平台不可读取")
                .text_sm()
                .text_color(t.muted_foreground);
            return;
        }
        for (index, (vendor, model, memory, usage)) in gpus.iter().enumerate() {
            if index > 0 {
                ui.separator();
            }
            ui.row().w_fill().items_center().gap(10).children(|ui| {
                icon_badge(ui, t, IconName::Monitor, t.warning, 30.0);
                ui.column().w(Sizing::FILL).gap(1).children(|ui| {
                    ui.text(model.clone())
                        .font_medium()
                        .text_size(13.0)
                        .truncate();
                    ui.text(vendor.clone())
                        .text_sm()
                        .text_color(t.muted_foreground)
                        .truncate();
                });
                ui.column().items_end().gap(1).children(|ui| {
                    ui.text(format!("显存 {memory}")).text_sm();
                    if let Some(usage) = usage {
                        ui.text(fmt_percent(*usage as f64 / 100.0))
                            .text_sm()
                            .text_color(t.muted_foreground);
                    }
                });
            });
        }
    });
}

// ---------------------------------------------------------------- 关于

fn about_page(_app: &mut HwApp, ui: &mut Ui<'_>, t: &Theme) {
    ui.card().children(|ui| {
        ui.row().w_fill().items_center().gap(16).children(|ui| {
            icon_badge(ui, t, IconName::Cpu, t.accent, 52.0);
            ui.column().w(Sizing::FILL).gap(4).children(|ui| {
                ui.row().items_center().gap(8).children(|ui| {
                    ui.text("系统硬件信息")
                        .text_size(20.0)
                        .font_semibold();
                    let _ = ui
                        .badge(format!("v{}", env!("CARGO_PKG_VERSION")))
                        .primary();
                });
                ui.text("一款用 Rust 编写的桌面硬件信息查看器，界面基于 CPUI 纯 CPU 渲染，不依赖 GPU 与系统 WebView。")
                    .text_sm()
                    .text_color(t.muted_foreground);
            });
        });
    });

    ui.row().w_fill().gap(14).items_stretch().children(|ui| {
        ui.card().w(Sizing::FILL).children(|ui| {
            card_title(ui, t, IconName::User, t.success, "作者", "");
            ui.row().items_center().gap(10).children(|ui| {
                icon_badge(ui, t, IconName::User, t.success, 38.0);
                ui.column().gap(1).children(|ui| {
                    ui.text(about::AUTHOR)
                        .font_semibold()
                        .text_size(15.0);
                    ui.text(format!("GitHub @{}", about::AUTHOR_GITHUB))
                        .text_sm()
                        .text_color(t.muted_foreground);
                });
            });
            ui.text("项目作者与维护者。")
                .text_sm()
                .text_color(t.muted_foreground);
        });

        ui.card().w(Sizing::FILL).children(|ui| {
            card_title(ui, t, IconName::Globe, t.accent, "GitHub 仓库", "");
            ui.row()
                .w_fill()
                .items_center()
                .gap(8)
                .p(10)
                .bg(t.muted)
                .rounded(t.radius_sm)
                .children(|ui| {
                    let _ = ui.icon(IconName::Link).size(14.0).text_color(t.accent);
                    ui.text(about::GITHUB_URL)
                        .text_sm()
                        .font_medium()
                        .text_color(t.accent)
                        .w_fill()
                        .truncate();
                });
            let mut open_error = None;
            ui.row().w_fill().gap(8).children(|ui| {
                if ui
                    .button("在浏览器中打开")
                    .icon(IconName::ExternalLink)
                    .small()
                    .primary()
                    .clicked()
                {
                    open_error = about::open_external(about::GITHUB_URL).err();
                }
                if ui
                    .button("复制地址")
                    .icon(IconName::Copy)
                    .small()
                    .clicked()
                {
                    ui.copy_text(about::GITHUB_URL.to_string());
                    ui.toast("已复制 GitHub 地址")
                        .icon(IconName::ClipboardCheck)
                        .success();
                }
            });
            if let Some(error) = open_error {
                ui.toast(format!("打开链接失败：{error}")).danger();
            }
            ui.text("源码、更新日志与各平台安装包都在这里发布。")
                .text_sm()
                .text_color(t.muted_foreground);
        });
    });

    ui.card().children(|ui| {
        card_title(ui, t, IconName::Info, t.accent, "应用信息", "");
        ui.grid_cols(2).w_fill().gap(10).children(|ui| {
            kv(ui, t, "名称", "系统硬件信息（hw-info）");
            kv(ui, t, "版本", format!("v{}", env!("CARGO_PKG_VERSION")));
            kv(ui, t, "简介", env!("CARGO_PKG_DESCRIPTION"));
            kv(ui, t, "开发语言", "Rust（2024 edition）");
            kv(ui, t, "界面框架", "CPUI 0.1.3 · 纯 CPU 渲染");
            kv(ui, t, "硬件采集", "sysinfo 0.40 + WMI / sysfs / system_profiler");
        });
    });
}

// ---------------------------------------------------------------- 工具

/// 一条硬件设备记录：图标、名称/型号、次要信息与右侧规格。
fn device_entry(
    ui: &mut Ui<'_>,
    t: &Theme,
    icon: IconName,
    color: Color,
    title: &str,
    subtitle: &str,
    right_top: &str,
    right_bottom: &str,
    bar: Option<f64>,
) {
    ui.column()
        .w_fill()
        .gap(7)
        .p(10)
        .bg(t.muted)
        .rounded(t.radius_sm)
        .children(|ui| {
            ui.row().w_fill().items_center().gap(10).children(|ui| {
                icon_badge(ui, t, icon, color, 30.0);
                ui.column().w(Sizing::FILL).gap(1).children(|ui| {
                    ui.text(title)
                        .font_medium()
                        .text_size(13.0)
                        .w_fill()
                        .truncate();
                    ui.text(subtitle)
                        .text_sm()
                        .text_color(t.muted_foreground)
                        .w_fill()
                        .truncate();
                });
                ui.column().w(180).items_end().gap(1).children(|ui| {
                    ui.text(right_top).text_sm().font_medium();
                    ui.text(right_bottom)
                        .text_sm()
                        .text_color(t.muted_foreground);
                });
            });
            if let Some(fraction) = bar {
                usage_bar(ui, fraction, load_color(t, fraction), 6.0);
            }
        });
}

/// 使用量与总量的比值，总量为 0 时返回 0。
fn frac(used: u64, total: u64) -> f64 {
    if total == 0 {
        0.0
    } else {
        (used as f64 / total as f64).clamp(0.0, 1.0)
    }
}

/// 频率（MHz）格式化为 GHz。
/// 取两条历史曲线中的最大值，留出余量作为图表上界。
fn chart_max(a: &std::collections::VecDeque<f32>, b: &std::collections::VecDeque<f32>) -> f32 {
    let peak = a.iter().chain(b.iter()).copied().fold(0.0f32, f32::max);
    (peak * 1.2).max(1024.0)
}
