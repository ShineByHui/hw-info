//! 主界面：侧边导航、顶部控制栏，以及八个硬件信息页面。

use cpui::{Align, Color, IconName, Sizing, Style, Theme, Ui};

use crate::app::{HwApp, Tab};
use crate::format::{
    disk_kind, fmt_bytes, fmt_capacity_decimal, fmt_link_speed, fmt_percent, fmt_rate, fmt_uint,
    fmt_uptime, fmt_unix_utc, load_color,
};
use crate::summary;
use crate::ui_kit::{area_chart, card_title, icon_badge, kv, metric, ring_gauge, stat_tile, usage_bar};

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

            ui.sidebar_label("导航");
            for tab in Tab::ALL {
                ui.sidebar_item(&mut app.tab, tab, tab.title()).icon(tab.icon());
            }

            ui.spacer();

            ui.column()
                .gap(5)
                .p(10)
                .bg(t.muted)
                .rounded(t.radius_sm)
                .children(|ui| {
                    ui.row().gap(6).items_center().children(|ui| {
                        let color = if app.paused { t.warning } else { t.success };
                        let _ = ui.canvas(8.0, 8.0).paint(move |p| {
                            p.rounded(cpui::Rect::new(1.0, 1.0, 6.0, 6.0), 3.0, color);
                        });
                        ui.text(if app.paused { "已暂停" } else { "自动刷新中" })
                            .text_sm()
                            .font_medium();
                    });
                    ui.text(format!("每 {} 秒更新 · v0.1.2", app.interval))
                        .text_sm()
                        .text_color(t.muted_foreground);
                });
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
                if app.paused {
                    let _ = ui.badge("已暂停").warning();
                } else {
                    let _ = ui.badge("实时").success();
                }
                let _ = ui.select(&mut app.interval, &INTERVALS).small().w(92);
                let pause_label = if app.paused { "继续" } else { "暂停" };
                let pause_icon = if app.paused { IconName::Play } else { IconName::Pause };
                if ui
                    .button(pause_label)
                    .icon(pause_icon)
                    .small()
                    .clicked()
                {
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
            });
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
            format!("已用 {} / {}", fmt_bytes(app.mem_used()), fmt_bytes(app.mem_total())),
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
                ring_gauge(ui, mem, load_color(t, mem), 168.0, fmt_percent(mem), "已使用".to_string());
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

/// 主显卡一行的展示数据；WMI 不可用时退回 sysinfo。
struct GpuBrief {
    name: String,
    memory: Option<String>,
    driver: Option<String>,
    discrete: bool,
}

fn gpu_brief(app: &HwApp) -> Option<GpuBrief> {
    if let Some(gpu) = app.summary.as_ref().and_then(|summary| summary.primary_gpu()) {
        return Some(GpuBrief {
            name: summary::clean(&gpu.name),
            // WMI 的 AdapterRAM 是 32 位字段，显存用 sysinfo 的读数补齐。
            memory: gpu
                .vram
                .or_else(|| sysinfo_vram(app, &gpu.name))
                .map(fmt_bytes),
            driver: gpu.driver.clone(),
            discrete: summary::is_discrete(&gpu.name),
        });
    }
    let gpus = app.gpus.as_ref()?;
    let gpu = gpus.iter().max_by_key(|gpu| gpu.total_memory().unwrap_or(0))?;
    let name = gpu.model().unwrap_or("未知型号").to_string();
    Some(GpuBrief {
        memory: gpu.total_memory().map(fmt_bytes),
        discrete: summary::is_discrete(&name),
        name: summary::clean(&name),
        driver: None,
    })
}

/// 按名称在 sysinfo 的显卡列表中找显存，找不到时取显存最大的那块。
fn sysinfo_vram(app: &HwApp, name: &str) -> Option<u64> {
    let gpus = app.gpus.as_ref()?;
    let target = name.to_uppercase();
    gpus.iter()
        .find(|gpu| {
            gpu.model()
                .map(|model| {
                    let model = model.to_uppercase();
                    target.contains(&model) || model.contains(&target)
                })
                .unwrap_or(false)
        })
        .or_else(|| gpus.iter().max_by_key(|gpu| gpu.total_memory().unwrap_or(0)))
        .and_then(|gpu| gpu.total_memory())
}

/// 系统盘的介质类型，取 sysinfo 对首个分区的判断。
fn primary_disk_kind(app: &HwApp) -> &'static str {
    app.disks()
        .first()
        .map(|disk| disk_kind(&disk.kind()))
        .unwrap_or("磁盘")
}

fn fmt_wh(milliwatt_hours: u32) -> String {
    format!("{:.1} Wh", milliwatt_hours as f64 / 1000.0)
}

fn basic_page(app: &mut HwApp, ui: &mut Ui<'_>, t: &Theme) {
    let hardware = app.summary.as_ref();
    let gpu = gpu_brief(app);

    let machine = hardware
        .map(|s| s.machine())
        .unwrap_or_else(|| app.info.host.clone());
    let chassis = hardware.map(|s| s.chassis_label()).unwrap_or("计算机");
    let os_name = hardware
        .and_then(|s| s.os_label())
        .unwrap_or_else(|| format!("{} {}", app.info.long_os, app.info.arch));
    let os_build = hardware.and_then(|s| s.os_build_detail());
    let mut subtitle = format!("{chassis} · {os_name}");
    if let Some(build) = &os_build {
        subtitle.push_str(&format!(" · 版本号 {build}"));
    }

    // ---- 整机抬头 ----
    ui.card().children(|ui| {
        ui.row().w_fill().items_center().gap(14).children(|ui| {
            icon_badge(ui, t, IconName::Laptop, t.accent, 46.0);
            ui.column().w(Sizing::FILL).gap(3).children(|ui| {
                ui.text(machine.clone())
                    .text_size(18.0)
                    .font_semibold()
                    .truncate();
                ui.text(subtitle.clone())
                    .text_sm()
                    .text_color(t.muted_foreground)
                    .truncate();
            });
            if let Some(gpu) = &gpu {
                let kind = if gpu.discrete { "独立显卡" } else { "集成显卡" };
                let _ = ui.badge(kind).primary();
                ui.column().w(220).items_end().gap(2).children(|ui| {
                    ui.text(gpu.name.clone())
                        .text_sm()
                        .font_medium()
                        .w_fill()
                        .truncate();
                    ui.text(match &gpu.memory {
                        Some(memory) => format!("显存 {memory}"),
                        None => "显存 —".to_string(),
                    })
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
                ui.text("正在通过 WMI 读取整机型号、内存条与显示设备…")
                    .text_sm()
                    .text_color(t.muted_foreground);
            });
        });
    } else if hardware.is_none() {
        ui.card().children(|ui| {
            ui.text("当前平台没有可用的 WMI 数据源，型号级信息来自 sysinfo 与 DMI")
                .text_sm()
                .text_color(t.muted_foreground);
        });
    }

    // ---- 逐行整理各硬件的显示值 ----
    // 处理器型号、核心数与频率 sysinfo 已有，不必再走一次 WMI 查询。
    let cpu_name = summary::clean(&app.info.cpu_brand);
    let cpu_detail = format!(
        "{} 核 {} 线程 · {}",
        app.info.physical_cores,
        app.logical_cores(),
        fmt_freq(app.frequency_mhz())
    );

    let board = hardware
        .and_then(|s| s.board_label())
        .or_else(|| {
            app.dmi
                .as_ref()
                .and_then(|dmi| match (&dmi.board_vendor, &dmi.board_name) {
                    (Some(vendor), Some(name)) => Some(format!("{} {name}", vendor.trim())),
                    (Some(vendor), None) => Some(vendor.clone()),
                    (None, Some(name)) => Some(name.clone()),
                    (None, None) => None,
                })
        })
        .unwrap_or_else(|| "—".to_string());
    let bios = hardware
        .and_then(|s| match (&s.bios_version, &s.bios_date) {
            (Some(version), Some(date)) => Some(format!("BIOS {version} · {date}")),
            (Some(version), None) => Some(format!("BIOS {version}")),
            _ => None,
        })
        .unwrap_or_default();

    let modules = hardware.map(|s| s.memory.as_slice()).unwrap_or(&[]);
    // 内存条容量之和比 sysinfo 的可用总量更接近标称值（后者扣除了一部分保留内存）。
    let module_total: u64 = modules.iter().filter_map(|module| module.size).sum();
    let mem_value = if module_total > 0 {
        fmt_bytes(module_total)
    } else {
        fmt_bytes(app.mem_total())
    };
    let mut mem_parts: Vec<String> = Vec::new();
    if let Some(module) = modules.first() {
        mem_parts.push(module.spec());
        mem_parts.push(format!("{} 条", modules.len()));
        if let (Some(rated), Some(actual)) = (module.rated_mhz, module.actual_mhz) {
            if actual > 0 && actual.abs_diff(rated) > 50 {
                mem_parts.push(format!("运行 {actual} MHz"));
            }
        }
    }
    let mem_detail = mem_parts.join(" · ");

    let primary_disk = hardware.and_then(|s| s.primary_disk.as_ref());
    let (disk_name, disk_detail) = match primary_disk {
        Some(disk) => (
            disk.label(),
            format!(
                "{} · {}",
                disk.bytes
                    .map(fmt_capacity_decimal)
                    .unwrap_or_else(|| "—".to_string()),
                primary_disk_kind(app)
            ),
        ),
        None => match app.disks().first() {
            Some(disk) => (
                disk.name().to_string_lossy().to_string(),
                format!(
                    "{} · {}",
                    fmt_bytes(disk.total_space()),
                    disk_kind(&disk.kind())
                ),
            ),
            None => ("—".to_string(), String::new()),
        },
    };

    let gpu_name = gpu
        .as_ref()
        .map(|gpu| gpu.name.clone())
        .unwrap_or_else(|| "—".to_string());
    let gpu_detail = gpu
        .as_ref()
        .map(|gpu| {
            let mut parts: Vec<String> = Vec::new();
            if let Some(memory) = &gpu.memory {
                parts.push(format!("显存 {memory}"));
            }
            if let Some(driver) = &gpu.driver {
                parts.push(format!("驱动 {driver}"));
            }
            parts.join(" · ")
        })
        .unwrap_or_default();

    let monitor = hardware.and_then(|s| s.monitors.first());
    let monitor_name = monitor
        .map(|monitor| monitor.label())
        .unwrap_or_else(|| "—".to_string());
    let display = hardware.and_then(|s| s.display());
    let monitor_detail = {
        let mut parts: Vec<String> = Vec::new();
        if let Some(inch) = monitor.and_then(|monitor| monitor.inch) {
            parts.push(format!("{inch:.1} 英寸"));
        }
        if let Some(display) = &display {
            parts.push(display.label());
        }
        parts.join(" · ")
    };

    let net = hardware.and_then(|s| s.primary_net());
    let net_name = net.map(|net| net.label()).unwrap_or_else(|| {
        app.networks()
            .first()
            .map(|(name, _)| name.to_string_lossy().to_string())
            .unwrap_or_else(|| "—".to_string())
    });
    let net_detail = net
        .map(|net| {
            let mut parts: Vec<String> = Vec::new();
            if let Some(connection) = &net.connection {
                parts.push(connection.clone());
            }
            if let Some(speed) = net.speed_bps.filter(|speed| *speed > 0 && *speed < u64::MAX / 4) {
                parts.push(fmt_link_speed(speed));
            }
            if let Some(mac) = &net.mac {
                parts.push(mac.clone());
            }
            parts.join(" · ")
        })
        .unwrap_or_default();

    let sound = hardware.and_then(|s| s.primary_sound());
    let sound_name = sound
        .map(|sound| sound.label())
        .unwrap_or_else(|| "—".to_string());
    let sound_detail = sound
        .and_then(|sound| sound.vendor.as_deref())
        .map(summary::vendor_cn)
        .unwrap_or_default();

    // ---- 基本硬件表 ----
    let battery = hardware.and_then(|s| s.battery.as_ref());
    let battery_value = battery
        .and_then(|battery| battery.charge)
        .map(|charge| format!("{charge}%"))
        .unwrap_or_default();
    let battery_detail = battery
        .map(|battery| {
            let mut parts = vec![if battery.on_ac {
                "已接通电源".to_string()
            } else {
                "使用电池".to_string()
            }];
            if let Some(full) = battery.full_mwh {
                parts.push(format!("满充 {}", fmt_wh(full)));
            }
            if let Some(wear) = battery.wear() {
                parts.push(format!("损耗 {wear:.1}%"));
            }
            parts.join(" · ")
        })
        .unwrap_or_default();

    ui.card().children(|ui| {
        card_title(ui, t, IconName::ListTree, t.accent, "基本硬件展示", "");
        let mut rows: Vec<(&str, IconName, Color, &str, &str)> = vec![
            (
                "系统",
                IconName::Info,
                t.success,
                os_name.as_str(),
                os_build.as_deref().unwrap_or(""),
            ),
            (
                "处理器",
                IconName::Cpu,
                t.accent,
                cpu_name.as_str(),
                cpu_detail.as_str(),
            ),
            (
                "主板",
                IconName::Server,
                t.accent,
                board.as_str(),
                bios.as_str(),
            ),
            (
                "内存",
                IconName::Layers,
                t.success,
                mem_value.as_str(),
                mem_detail.as_str(),
            ),
            (
                "主硬盘",
                IconName::HardDrive,
                t.warning,
                disk_name.as_str(),
                disk_detail.as_str(),
            ),
            (
                "主显卡",
                IconName::Monitor,
                t.warning,
                gpu_name.as_str(),
                gpu_detail.as_str(),
            ),
            (
                "显示器",
                IconName::Monitor,
                t.accent_hover,
                monitor_name.as_str(),
                monitor_detail.as_str(),
            ),
            (
                "网卡",
                IconName::Wifi,
                t.accent_hover,
                net_name.as_str(),
                net_detail.as_str(),
            ),
            (
                "声卡",
                IconName::Volume,
                t.accent,
                sound_name.as_str(),
                sound_detail.as_str(),
            ),
        ];
        if battery.is_some() {
            rows.push((
                "电池",
                IconName::Zap,
                t.warning,
                battery_value.as_str(),
                battery_detail.as_str(),
            ));
        }
        for (index, (label, icon, color, value, detail)) in rows.iter().enumerate() {
            if index > 0 {
                ui.separator();
            }
            spec_row(ui, t, *icon, *color, label, value, detail);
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
                "内存插槽",
                &format!("{} 条", modules.len()),
            );
            if modules.is_empty() {
                ui.text("未读取到内存条明细，仅显示总容量")
                    .text_sm()
                    .text_color(t.muted_foreground);
                return;
            }
            for (index, module) in modules.iter().enumerate() {
                if index > 0 {
                    ui.separator();
                }
                let mut parts: Vec<String> = Vec::new();
                if let Some(slot) = &module.slot {
                    parts.push(slot.clone());
                }
                if let Some(part) = &module.part {
                    parts.push(part.clone());
                }
                ui.column().gap(2).children(|ui| {
                    ui.text(module.label())
                        .font_medium()
                        .text_size(13.0)
                        .truncate();
                    ui.text(if parts.is_empty() {
                        "—".to_string()
                    } else {
                        parts.join(" · ")
                    })
                    .text_sm()
                    .text_color(t.muted_foreground)
                    .truncate();
                });
            }
        });

        ui.card().w(Sizing::FILL).children(|ui| {
            let disks = hardware.map(|s| s.disks.as_slice()).unwrap_or(&[]);
            let total = if disks.is_empty() {
                app.disks().len()
            } else {
                disks.len()
            };
            card_title(
                ui,
                t,
                IconName::HardDrive,
                t.warning,
                "存储设备",
                &format!("{total} 块"),
            );
            if disks.is_empty() {
                let rows = disk_rows(app);
                if rows.is_empty() {
                    ui.text("未检测到磁盘")
                        .text_sm()
                        .text_color(t.muted_foreground);
                    return;
                }
                for (index, row) in rows.iter().enumerate() {
                    if index > 0 {
                        ui.separator();
                    }
                    ui.column().gap(2).children(|ui| {
                        ui.text(format!("{}  {}", row.mount, row.name))
                            .font_medium()
                            .text_size(13.0)
                            .truncate();
                        ui.text(format!("{} · {}", fmt_bytes(row.total), row.kind))
                            .text_sm()
                            .text_color(t.muted_foreground)
                            .truncate();
                    });
                }
                return;
            }
            for (index, disk) in disks.iter().enumerate() {
                if index > 0 {
                    ui.separator();
                }
                let mut parts: Vec<String> = Vec::new();
                if let Some(bytes) = disk.bytes {
                    parts.push(fmt_capacity_decimal(bytes));
                }
                // NVMe 硬盘在 WMI 里同样报 SCSI，只有移动硬盘等接口才值得展示。
                if let Some(interface) = &disk.interface {
                    if !interface.eq_ignore_ascii_case("SCSI") {
                        parts.push(interface.clone());
                    }
                }
                let is_primary = primary_disk
                    .map(|primary| primary.model == disk.model)
                    .unwrap_or(false);
                if is_primary {
                    parts.push("系统盘".to_string());
                }
                ui.column().gap(2).children(|ui| {
                    ui.text(disk.label())
                        .font_medium()
                        .text_size(13.0)
                        .truncate();
                    ui.text(parts.join(" · "))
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
            let monitors = hardware.map(|s| s.monitors.as_slice()).unwrap_or(&[]);
            card_title(
                ui,
                t,
                IconName::Monitor,
                t.accent,
                "显示器",
                &format!("{} 台", monitors.len()),
            );
            if monitors.is_empty() {
                ui.text("未读取到显示器信息（需要 Windows WMI）")
                    .text_sm()
                    .text_color(t.muted_foreground);
                return;
            }
            for (index, monitor) in monitors.iter().enumerate() {
                if index > 0 {
                    ui.separator();
                }
                ui.text(monitor.label())
                    .font_medium()
                    .text_size(13.0)
                    .truncate();
                ui.grid_cols(2).w_fill().gap(10).children(|ui| {
                    kv(
                        ui,
                        t,
                        "厂商",
                        monitor
                            .vendor
                            .as_deref()
                            .map(summary::vendor_cn)
                            .unwrap_or_else(|| "—".to_string()),
                    );
                    kv(
                        ui,
                        t,
                        "面板型号",
                        monitor
                            .id
                            .clone()
                            .unwrap_or_else(|| "—".to_string()),
                    );
                    kv(
                        ui,
                        t,
                        "屏幕尺寸",
                        monitor
                            .inch
                            .map(|inch| format!("{inch:.1} 英寸"))
                            .unwrap_or_else(|| "—".to_string()),
                    );
                    kv(
                        ui,
                        t,
                        "分辨率",
                        display
                            .as_ref()
                            .map(|display| display.resolution.clone())
                            .unwrap_or_else(|| "—".to_string()),
                    );
                    kv(
                        ui,
                        t,
                        "刷新率",
                        display
                            .as_ref()
                            .and_then(|display| display.refresh_hz)
                            .map(|hz| format!("{hz} Hz"))
                            .unwrap_or_else(|| "—".to_string()),
                    );
                });
            }
        });

        ui.card().w(Sizing::FILL).children(|ui| {
            let all = hardware.map(|s| s.sounds.as_slice()).unwrap_or(&[]);
            // 虚拟声卡与音频增强器对硬件清单没有意义，这里过滤掉。
            let sounds: Vec<&summary::SoundDevice> = all
                .iter()
                .filter(|sound| !summary::is_virtual_sound(&sound.name))
                .collect();
            card_title(
                ui,
                t,
                IconName::Volume,
                t.accent,
                "音频设备",
                &format!("{} 个", sounds.len()),
            );
            if sounds.is_empty() {
                ui.text("未读取到音频设备（需要 Windows WMI）")
                    .text_sm()
                    .text_color(t.muted_foreground);
                return;
            }
            for (index, sound) in sounds.iter().enumerate() {
                if index > 0 {
                    ui.separator();
                }
                ui.column().gap(2).children(|ui| {
                    ui.text(sound.label()).text_size(12.5).truncate();
                    ui.text(
                        sound
                            .vendor
                            .as_deref()
                            .map(summary::vendor_cn)
                            .unwrap_or_else(|| "—".to_string()),
                    )
                    .text_sm()
                    .text_color(t.muted_foreground)
                    .truncate();
                });
            }
        });
    });

    // ---- 主板固件与电池 ----
    ui.row().w_fill().gap(14).items_stretch().children(|ui| {
        ui.card().w(Sizing::FILL).children(|ui| {
            card_title(ui, t, IconName::Server, t.accent, "主板与固件", "");
            let dmi = app.dmi.as_ref();
            let entries: [(&str, Option<String>); 7] = [
                (
                    "系统厂商",
                    hardware
                        .and_then(|s| s.system_vendor.clone())
                        .or_else(|| dmi.and_then(|d| d.system_vendor.clone()))
                        .map(|value| summary::vendor_cn(&value)),
                ),
                (
                    "产品型号",
                    hardware
                        .and_then(|s| s.system_model.clone())
                        .or_else(|| dmi.and_then(|d| d.product_name.clone())),
                ),
                (
                    "主板厂商",
                    hardware
                        .and_then(|s| s.board_vendor.clone())
                        .or_else(|| dmi.and_then(|d| d.board_vendor.clone()))
                        .map(|value| summary::vendor_cn(&value)),
                ),
                (
                    "主板型号",
                    hardware
                        .and_then(|s| s.board_name.clone())
                        .or_else(|| dmi.and_then(|d| d.board_name.clone())),
                ),
                (
                    "BIOS 厂商",
                    hardware
                        .and_then(|s| s.bios_vendor.clone())
                        .or_else(|| dmi.and_then(|d| d.bios_vendor.clone())),
                ),
                (
                    "BIOS 版本",
                    hardware
                        .and_then(|s| s.bios_version.clone())
                        .or_else(|| dmi.and_then(|d| d.bios_version.clone())),
                ),
                (
                    "BIOS 日期",
                    hardware
                        .and_then(|s| s.bios_date.clone())
                        .or_else(|| dmi.and_then(|d| d.bios_date.clone())),
                ),
            ];
            let empty = entries.iter().all(|(_, value)| value.is_none());
            if empty {
                ui.text("当前平台未提供主板与固件信息")
                    .text_sm()
                    .text_color(t.muted_foreground);
                return;
            }
            ui.grid_cols(2).w_fill().gap(10).children(|ui| {
                for (key, value) in entries.iter() {
                    if let Some(value) = value {
                        kv(ui, t, key, value);
                    }
                }
            });
        });

        ui.card().w(Sizing::FILL).children(|ui| {
            card_title(ui, t, IconName::Zap, t.warning, "电池", "");
            match hardware.and_then(|s| s.battery.as_ref()) {
                Some(battery) => {
                    let charge = battery.charge.unwrap_or(0);
                    let fraction = charge as f64 / 100.0;
                    ui.row().w_fill().items_center().justify_between().children(|ui| {
                        ui.text(format!("{charge}%"))
                            .text_size(22.0)
                            .font_semibold();
                        ui.text(if battery.on_ac {
                            "已接通电源"
                        } else {
                            "使用电池中"
                        })
                        .text_sm()
                        .text_color(if battery.on_ac { t.success } else { t.warning });
                    });
                    usage_bar(ui, fraction, load_color(t, fraction), 8.0);
                    kv(
                        ui,
                        t,
                        "满充容量",
                        battery
                            .full_mwh
                            .map(fmt_wh)
                            .unwrap_or_else(|| "—".to_string()),
                    );
                    kv(
                        ui,
                        t,
                        "循环次数",
                        battery
                            .cycles
                            .map(|cycles| format!("{cycles} 次"))
                            .unwrap_or_else(|| "—".to_string()),
                    );
                    kv(
                        ui,
                        t,
                        "损耗",
                        battery
                            .wear()
                            .map(|wear| format!("{wear:.1}%"))
                            .unwrap_or_else(|| "—".to_string()),
                    );
                }
                None => {
                    ui.text("未检测到电池（台式机或固件未上报）")
                        .text_sm()
                        .text_color(t.muted_foreground);
                }
            }
        });
    });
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
        .as_ref()
        .map(|gpus| {
            gpus.iter()
                .map(|gpu| {
                    let vendor = gpu.vendor().unwrap_or("未知厂商").to_string();
                    let model = gpu.model().unwrap_or("未知型号").to_string();
                    let memory = match (gpu.used_memory(), gpu.total_memory()) {
                        (Some(used), Some(total)) => {
                            format!("{} / {}", fmt_bytes(used), fmt_bytes(total))
                        }
                        (_, Some(total)) => fmt_bytes(total),
                        _ => "—".to_string(),
                    };
                    (vendor, model, memory, gpu.usage(), gpu.pci().to_string())
                })
                .collect()
        })
        .unwrap_or_default();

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
            let color = if row.up { t.success } else { t.muted_foreground };
            device_entry(
                ui,
                t,
                IconName::Wifi,
                color,
                &row.name,
                &format!("{} · {}", row.ip, row.mac),
                &row.state,
                &format!(
                    "↓ {}  ↑ {}",
                    fmt_rate(row.rx_rate),
                    fmt_rate(row.tx_rate)
                ),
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
                            ui.text(format!("{load:.0}%"))
                                .text_sm()
                                .text_color(color);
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
            format!("已用 {}", fmt_percent(frac(total.saturating_sub(free), total))),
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
                        ui.text(fmt_bytes(row.total)).font_semibold().text_size(13.0);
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
            let color = if row.up { t.success } else { t.muted_foreground };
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
                    ui.text(format!("↓ {}  ↑ {}", fmt_rate(row.rx_rate), fmt_rate(row.tx_rate)))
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
        .as_ref()
        .map(|gpus| {
            gpus.iter()
                .map(|gpu| {
                    let vendor = gpu.vendor().unwrap_or("未知厂商").to_string();
                    let model = gpu.model().unwrap_or("未知型号").to_string();
                    let memory = match (gpu.used_memory(), gpu.total_memory()) {
                        (Some(used), Some(total)) => {
                            format!("{} / {}", fmt_bytes(used), fmt_bytes(total))
                        }
                        (_, Some(total)) => fmt_bytes(total),
                        _ => "—".to_string(),
                    };
                    (vendor, model, memory, gpu.usage())
                })
                .collect()
        })
        .unwrap_or_default();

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
                    ui.text(model.clone()).font_medium().text_size(13.0).truncate();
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
fn fmt_freq(mhz: u64) -> String {
    if mhz == 0 {
        "—".to_string()
    } else {
        format!("{:.2} GHz", mhz as f64 / 1000.0)
    }
}

/// 取两条历史曲线中的最大值，留出余量作为图表上界。
fn chart_max(a: &std::collections::VecDeque<f32>, b: &std::collections::VecDeque<f32>) -> f32 {
    let peak = a
        .iter()
        .chain(b.iter())
        .copied()
        .fold(0.0f32, f32::max);
    (peak * 1.2).max(1024.0)
}
