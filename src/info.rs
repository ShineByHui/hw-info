//! 「基本信息」页的数据模型。
//!
//! 页面渲染、复制到剪贴板、导出为文件都吃同一份 [`BasicInfo`]，
//! 避免三处各自计算一遍导致数值不一致。

use cpui::IconName;

use crate::app::HwApp;
use crate::format::{disk_kind, fmt_bytes, fmt_capacity_decimal, fmt_freq, fmt_link_speed};
use crate::summary;

/// Mac 的内存焊在主板上，没有插槽可数；其余平台按插槽展示。
pub const MEMORY_TITLE: &str = if cfg!(target_os = "macos") {
    "板载内存"
} else {
    "内存插槽"
};

/// 基本硬件表里的一行。
pub struct SpecRow {
    pub label: &'static str,
    pub value: String,
    pub detail: String,
}

/// 主显卡摘要。
pub struct GpuInfo {
    pub name: String,
    pub memory: Option<String>,
    pub discrete: bool,
}

impl GpuInfo {
    /// 「独立显卡」/「集成显卡」。
    pub fn badge(&self) -> &'static str {
        if self.discrete {
            "独立显卡"
        } else {
            "集成显卡"
        }
    }

    /// 顶部显存标签。Apple Silicon 是统一内存，没有独立显存读数，
    /// 不能写成「显存 —」，也不把系统内存冒充成显存。
    pub fn memory_text(&self) -> String {
        let label = if cfg!(target_os = "macos") {
            "统一内存"
        } else {
            "显存"
        };
        match &self.memory {
            Some(memory) => format!("{label} {memory}"),
            None if cfg!(target_os = "macos") => label.to_string(),
            None => format!("{label} —"),
        }
    }
}

/// 电池摘要。
pub struct BatteryInfo {
    pub charge: u32,
    pub on_ac: bool,
    pub full: Option<String>,
    pub cycles: Option<String>,
    pub wear: Option<String>,
}

impl BatteryInfo {
    pub fn fraction(&self) -> f64 {
        (self.charge as f64 / 100.0).clamp(0.0, 1.0)
    }

    pub fn state(&self) -> &'static str {
        if self.on_ac {
            "已接通电源"
        } else {
            "使用电池中"
        }
    }
}

/// 一条显示器：标题加若干键值。
pub struct MonitorInfo {
    pub label: String,
    pub details: Vec<(&'static str, String)>,
}

/// 一块网卡：型号加连接名称、状态、速率与 MAC。
pub struct NetInfo {
    pub label: String,
    pub details: Vec<(&'static str, String)>,
}

pub struct BasicInfo {
    pub machine: String,
    pub subtitle: String,
    pub gpu: Option<GpuInfo>,
    pub rows: Vec<SpecRow>,
    pub memory_slots: Vec<(String, String)>,
    pub storage: Vec<(String, String)>,
    pub monitors: Vec<MonitorInfo>,
    pub sounds: Vec<(String, String)>,
    pub nets: Vec<NetInfo>,
    pub firmware: Vec<(&'static str, String)>,
    pub battery: Option<BatteryInfo>,
}

impl BasicInfo {
    pub fn collect(app: &HwApp) -> BasicInfo {
        let hardware = app.summary.as_ref();
        let gpu = gpu_info(app);

        let machine = hardware
            .map(|summary| summary.machine())
            .unwrap_or_else(|| app.info.host.clone());
        let chassis = hardware
            .map(|summary| summary.chassis_label())
            .unwrap_or("计算机");
        let os_name = hardware
            .and_then(|summary| summary.os_label())
            .unwrap_or_else(|| format!("{} {}", app.info.long_os, app.info.arch));
        let os_build = hardware.and_then(|summary| summary.os_build_detail());
        let mut subtitle = format!("{chassis} · {os_name}");
        if let Some(build) = &os_build {
            // Windows 是构建号，Linux 是内核版本（自带「内核」前缀）。
            subtitle.push_str(&format!(" · {build}"));
        }

        // 处理器型号、核心数与频率 sysinfo 已有，不必再走一次 WMI 查询。
        let cpu_name = summary::clean(&app.info.cpu_brand);
        let cpu_detail = format!(
            "{} 核 {} 线程 · {}",
            app.info.physical_cores,
            app.logical_cores(),
            fmt_freq(app.frequency_mhz())
        );

        let board = hardware
            .and_then(|summary| summary.board_label())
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
            .and_then(
                |summary| match (&summary.bios_version, &summary.bios_date) {
                    (Some(version), Some(date)) => Some(format!("BIOS {version} · {date}")),
                    (Some(version), None) => Some(format!("BIOS {version}")),
                    _ => None,
                },
            )
            .unwrap_or_default();

        let modules = hardware
            .map(|summary| summary.memory.as_slice())
            .unwrap_or(&[]);
        // 内存条容量之和比 sysinfo 的可用总量更接近标称值（后者扣除了保留内存）。
        let module_total: u64 = modules.iter().filter_map(|module| module.size).sum();
        let memory_total = if module_total > 0 {
            fmt_bytes(module_total)
        } else {
            fmt_bytes(app.mem_total())
        };
        let mut memory_parts: Vec<String> = Vec::new();
        if let Some(module) = modules.first() {
            memory_parts.push(module.spec());
            memory_parts.push(format!("{} 条", modules.len()));
            if let (Some(rated), Some(actual)) = (module.rated_mhz, module.actual_mhz) {
                if actual > 0 && actual.abs_diff(rated) > 50 {
                    memory_parts.push(format!("运行 {actual} MHz"));
                }
            }
        }

        let primary_disk = hardware.and_then(|summary| summary.primary_disk.as_ref());
        let (disk_name, disk_detail) = match primary_disk {
            Some(disk) => (
                disk.label(),
                format!(
                    "{} · {}",
                    disk.bytes
                        .map(fmt_capacity_decimal)
                        .unwrap_or_else(|| "—".to_string()),
                    disk_kind_label(app, disk)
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

        let (gpu_name, gpu_detail) = match &gpu {
            Some(gpu) => {
                let mut parts: Vec<String> = Vec::new();
                if let Some(memory) = &gpu.memory {
                    parts.push(format!("显存 {memory}"));
                }
                if let Some(hardware) = hardware {
                    if let Some(device) = hardware.primary_gpu() {
                        if let Some(driver) = &device.driver {
                            parts.push(format!("驱动 {driver}"));
                        }
                    }
                }
                (gpu.name.clone(), parts.join(" · "))
            }
            None => ("—".to_string(), String::new()),
        };

        let monitor = hardware.and_then(|summary| summary.monitors.first());
        let display = hardware.and_then(|summary| summary.display());
        let monitor_name = monitor
            .map(|monitor| monitor.label())
            .or_else(|| display.as_ref().map(|display| display.resolution.clone()))
            .unwrap_or_else(|| "—".to_string());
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

        let net = hardware.and_then(|summary| summary.primary_net());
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
                if let Some(speed) = net
                    .speed_bps
                    .filter(|speed| *speed > 0 && *speed < u64::MAX / 4)
                {
                    parts.push(fmt_link_speed(speed));
                }
                if let Some(mac) = &net.mac {
                    parts.push(mac.clone());
                }
                parts.join(" · ")
            })
            .unwrap_or_default();

        let sound = hardware.and_then(|summary| summary.primary_sound());
        let sound_name = sound
            .map(|sound| sound.label())
            .unwrap_or_else(|| "—".to_string());
        // 名称里已经带了厂商（如「瑞昱 ALC256」）就不再重复显示。
        let sound_detail = sound
            .and_then(|sound| {
                let vendor = summary::vendor_cn(sound.vendor.as_deref()?);
                (!vendor.is_empty() && !sound.label().contains(&vendor)).then_some(vendor)
            })
            .unwrap_or_default();

        let battery = hardware
            .and_then(|summary| summary.battery.as_ref())
            .map(|battery| BatteryInfo {
                charge: battery.charge.unwrap_or(0),
                on_ac: battery.on_ac,
                full: battery.full_mwh.map(fmt_wh),
                cycles: battery.cycles.map(|cycles| format!("{cycles} 次")),
                wear: battery.wear().map(|wear| format!("{wear:.1}%")),
            });

        let mut rows = vec![
            SpecRow {
                label: "系统",
                value: os_name.clone(),
                detail: os_build.clone().unwrap_or_default(),
            },
            SpecRow {
                label: "处理器",
                value: cpu_name,
                detail: cpu_detail,
            },
            SpecRow {
                label: "主板",
                value: board,
                detail: bios,
            },
            SpecRow {
                label: "内存",
                value: memory_total.clone(),
                detail: memory_parts.join(" · "),
            },
            SpecRow {
                label: "主硬盘",
                value: disk_name,
                detail: disk_detail,
            },
            SpecRow {
                label: "主显卡",
                value: gpu_name,
                detail: gpu_detail,
            },
            SpecRow {
                label: "显示器",
                value: monitor_name,
                detail: monitor_detail,
            },
            SpecRow {
                label: "网卡",
                value: net_name,
                detail: net_detail,
            },
            SpecRow {
                label: "声卡",
                value: sound_name,
                detail: sound_detail,
            },
        ];
        if let Some(battery) = &battery {
            let mut parts = vec![battery.state().to_string()];
            if let Some(full) = &battery.full {
                parts.push(format!("满充 {full}"));
            }
            if let Some(wear) = &battery.wear {
                parts.push(format!("损耗 {wear}"));
            }
            rows.push(SpecRow {
                label: "电池",
                value: format!("{}%", battery.charge),
                detail: parts.join(" · "),
            });
        }

        let memory_slots = modules
            .iter()
            .enumerate()
            .map(|(index, module)| {
                let mut parts: Vec<String> = Vec::new();
                if let Some(slot) = &module.slot {
                    parts.push(slot.clone());
                }
                if let Some(part) = &module.part {
                    parts.push(part.clone());
                }
                let slot = if parts.is_empty() {
                    empty_slot_label(index)
                } else {
                    parts.join(" · ")
                };
                (module.label(), slot)
            })
            .collect();

        let storage = match hardware {
            Some(summary) if !summary.disks.is_empty() => summary
                .disks
                .iter()
                .map(|disk| {
                    let mut parts: Vec<String> = Vec::new();
                    if let Some(bytes) = disk.bytes {
                        parts.push(fmt_capacity_decimal(bytes));
                    }
                    if let Some(kind) = &disk.kind {
                        parts.push(kind.clone());
                    }
                    // NVMe 在 WMI 里同样报 SCSI，只有移动硬盘等接口才值得展示。
                    if let Some(interface) = &disk.interface {
                        if !interface.eq_ignore_ascii_case("SCSI") {
                            parts.push(interface.clone());
                        }
                    }
                    if summary
                        .primary_disk
                        .as_ref()
                        .map(|primary| primary.model == disk.model)
                        .unwrap_or(false)
                    {
                        parts.push("系统盘".to_string());
                    }
                    (disk.label(), parts.join(" · "))
                })
                .collect(),
            _ => app
                .disks()
                .iter()
                .map(|disk| {
                    (
                        format!(
                            "{}  {}",
                            disk.mount_point().display(),
                            disk.name().to_string_lossy()
                        ),
                        format!(
                            "{} · {}",
                            fmt_bytes(disk.total_space()),
                            disk_kind(&disk.kind())
                        ),
                    )
                })
                .collect(),
        };

        let monitors = hardware
            .map(|summary| {
                summary
                    .monitors
                    .iter()
                    .map(|monitor| {
                        let mut details: Vec<(&'static str, String)> = Vec::new();
                        details.push((
                            "厂商",
                            monitor
                                .vendor
                                .as_deref()
                                .map(summary::vendor_cn)
                                .unwrap_or_else(|| "—".to_string()),
                        ));
                        details.push((
                            "面板型号",
                            monitor.id.clone().unwrap_or_else(|| "—".to_string()),
                        ));
                        details.push((
                            "屏幕尺寸",
                            monitor
                                .inch
                                .map(|inch| format!("{inch:.1} 英寸"))
                                .unwrap_or_else(|| "—".to_string()),
                        ));
                        details.push((
                            "分辨率",
                            display
                                .as_ref()
                                .map(|display| display.resolution.clone())
                                .unwrap_or_else(|| "—".to_string()),
                        ));
                        details.push((
                            "刷新率",
                            display
                                .as_ref()
                                .and_then(|display| display.refresh_hz)
                                .map(|hz| format!("{hz} Hz"))
                                .unwrap_or_else(|| "—".to_string()),
                        ));
                        MonitorInfo {
                            label: monitor.label(),
                            details,
                        }
                    })
                    .collect()
            })
            .unwrap_or_default();

        let sounds = hardware
            .map(|summary| {
                summary
                    .sounds
                    .iter()
                    .filter(|sound| !summary::is_virtual_sound(&sound.name))
                    .map(|sound| {
                        let name = sound.label();
                        let vendor = sound
                            .vendor
                            .as_deref()
                            .map(summary::vendor_cn)
                            .unwrap_or_default();
                        // 名字里已经带了厂商就不再重复显示。
                        let vendor = if vendor.is_empty() || name.contains(&vendor) {
                            String::new()
                        } else {
                            vendor
                        };
                        (name, vendor)
                    })
                    .collect()
            })
            .unwrap_or_default();

        let firmware = firmware_rows(app);

        // 全部物理网卡（含被禁用 / 未插线的有线网卡），不只展示当前在用的那一块。
        let mut nets: Vec<NetInfo> = hardware
            .map(|summary| {
                summary
                    .net_adapters()
                    .into_iter()
                    .map(|net| {
                        let speed = net
                            .speed_bps
                            .filter(|speed| *speed > 0 && *speed < u64::MAX / 4)
                            .map(fmt_link_speed)
                            .unwrap_or_else(|| "—".to_string());
                        let mut details: Vec<(&'static str, String)> = Vec::new();
                        details.push(("类型", net.kind_label().to_string()));
                        if let Some(connection) = &net.connection {
                            details.push(("连接名称", connection.clone()));
                        }
                        details.push((
                            "状态",
                            if net.enabled { "已启用" } else { "已禁用" }.to_string(),
                        ));
                        details.push(("最大网速", speed));
                        details.push((
                            "MAC 地址",
                            net.mac.clone().unwrap_or_else(|| "—".to_string()),
                        ));
                        NetInfo {
                            label: net.label(),
                            details,
                        }
                    })
                    .collect()
            })
            .unwrap_or_default();
        // 平台明细不可用时退回 sysinfo 的活动网卡，至少不至于整段空白。
        if nets.is_empty() {
            nets = app
                .networks()
                .iter()
                .map(|(name, data)| {
                    let up = matches!(
                        data.operational_state(),
                        sysinfo::InterfaceOperationalState::Up
                    );
                    let mut details: Vec<(&'static str, String)> = vec![
                        ("状态", if up { "已连接" } else { "未连接" }.to_string()),
                        ("MAC 地址", data.mac_address().to_string()),
                    ];
                    let address = data
                        .ip_networks()
                        .first()
                        .map(|ip| format!("{}/{}", ip.addr, ip.prefix));
                    if let Some(address) = address {
                        details.push(("IP 地址", address));
                    }
                    NetInfo {
                        label: name.to_string_lossy().to_string(),
                        details,
                    }
                })
                .collect();
        }

        BasicInfo {
            machine,
            subtitle,
            gpu,
            rows,
            memory_slots,
            storage,
            monitors,
            sounds,
            nets,
            firmware,
            battery,
        }
    }

    /// 列表里的图标与配色，页面渲染用。
    pub fn row_icon(label: &str) -> IconName {
        match label {
            "系统" => IconName::Info,
            "处理器" => IconName::Cpu,
            "主板" => IconName::Server,
            "内存" => IconName::Layers,
            "主硬盘" => IconName::HardDrive,
            "主显卡" => IconName::Monitor,
            "显示器" => IconName::Monitor,
            "网卡" => IconName::Wifi,
            "声卡" => IconName::Volume,
            "电池" => IconName::Battery,
            _ => IconName::Info,
        }
    }

    /// 导出成纯文本；复制到剪贴板也用它。
    pub fn to_text(&self) -> String {
        let mut text = String::new();
        text.push_str("系统硬件信息 · 基本信息\n");
        text.push_str(&format!("导出时间：{}\n", now_text()));
        text.push_str("----------------------------------------\n");
        text.push_str(&format!("整机型号：{}\n", self.machine));
        text.push_str(&format!("设备类型：{}\n", self.subtitle));
        if let Some(gpu) = &self.gpu {
            let mut line = format!("主显卡：{}（{}", gpu.name, gpu.badge());
            if let Some(memory) = &gpu.memory {
                line.push_str(&format!("，显存 {memory}"));
            }
            line.push_str("）");
            text.push('\n');
            text.push_str(&line);
            text.push('\n');
        }
        text.push('\n');
        text.push_str("【基本硬件】\n");
        for row in &self.rows {
            text.push_str(&line(&row.label, &row.value, &row.detail));
            text.push('\n');
        }

        if !self.memory_slots.is_empty() {
            text.push('\n');
            text.push_str(&format!(
                "【{}】共 {} 条\n",
                MEMORY_TITLE,
                self.memory_slots.len()
            ));
            for (label, slot) in &self.memory_slots {
                text.push_str(&format!("- {label}（{slot}）\n"));
            }
        }
        if !self.storage.is_empty() {
            text.push('\n');
            text.push_str(&format!("【存储设备】共 {} 块\n", self.storage.len()));
            for (model, detail) in &self.storage {
                text.push_str(&format!("- {}\n", join(model, detail)));
            }
        }
        if !self.monitors.is_empty() {
            text.push('\n');
            text.push_str("【显示器】\n");
            for monitor in &self.monitors {
                text.push_str(&format!("- {}\n", monitor.label));
                for (key, value) in &monitor.details {
                    text.push_str(&format!("    {key}：{value}\n"));
                }
            }
        }
        if !self.sounds.is_empty() {
            text.push('\n');
            text.push_str(&format!("【音频设备】共 {} 个\n", self.sounds.len()));
            for (name, vendor) in &self.sounds {
                // 名字里已经带了厂商（如「瑞昱 High Definition Audio」）就不再重复。
                if name.contains(vendor.as_str()) {
                    text.push_str(&format!("- {name}\n"));
                } else {
                    text.push_str(&format!("- {}\n", join(name, vendor)));
                }
            }
        }
        if !self.nets.is_empty() {
            text.push('\n');
            text.push_str(&format!("【网卡】共 {} 个\n", self.nets.len()));
            for net in &self.nets {
                text.push_str(&format!("- {}\n", net.label));
                for (key, value) in &net.details {
                    text.push_str(&format!("    {key}：{value}\n"));
                }
            }
        }
        if !self.firmware.is_empty() {
            text.push('\n');
            text.push_str("【主板与固件】\n");
            for (key, value) in &self.firmware {
                text.push_str(&format!("{key}：{value}\n"));
            }
        }
        if let Some(battery) = &self.battery {
            text.push('\n');
            text.push_str("【电池】\n");
            text.push_str(&format!(
                "剩余电量：{}%（{}）\n",
                battery.charge,
                battery.state()
            ));
            if let Some(full) = &battery.full {
                text.push_str(&format!("满充容量：{full}\n"));
            }
            if let Some(cycles) = &battery.cycles {
                text.push_str(&format!("循环次数：{cycles}\n"));
            }
            if let Some(wear) = &battery.wear {
                text.push_str(&format!("容量损耗：{wear}\n"));
            }
        }
        text
    }
}

/// 主板与固件键值，优先取 WMI，退回 DMI。
fn firmware_rows(app: &HwApp) -> Vec<(&'static str, String)> {
    let hardware = app.summary.as_ref();
    let dmi = app.dmi.as_ref();
    let entries: [(&'static str, Option<String>); 7] = [
        (
            "系统厂商",
            hardware
                .and_then(|summary| summary.system_vendor.clone())
                .or_else(|| dmi.and_then(|dmi| dmi.system_vendor.clone()))
                .map(|value| summary::vendor_cn(&value)),
        ),
        (
            "产品型号",
            hardware
                .and_then(|summary| summary.system_model.clone())
                .or_else(|| dmi.and_then(|dmi| dmi.product_name.clone())),
        ),
        (
            "主板厂商",
            hardware
                .and_then(|summary| summary.board_vendor.clone())
                .or_else(|| dmi.and_then(|dmi| dmi.board_vendor.clone()))
                .map(|value| summary::vendor_cn(&value)),
        ),
        (
            "主板型号",
            hardware
                .and_then(|summary| summary.board_name.clone())
                .or_else(|| dmi.and_then(|dmi| dmi.board_name.clone())),
        ),
        (
            "BIOS 厂商",
            hardware
                .and_then(|summary| summary.bios_vendor.clone())
                .or_else(|| dmi.and_then(|dmi| dmi.bios_vendor.clone())),
        ),
        (
            "BIOS 版本",
            hardware
                .and_then(|summary| summary.bios_version.clone())
                .or_else(|| dmi.and_then(|dmi| dmi.bios_version.clone())),
        ),
        (
            "BIOS 日期",
            hardware
                .and_then(|summary| summary.bios_date.clone())
                .or_else(|| dmi.and_then(|dmi| dmi.bios_date.clone())),
        ),
    ];
    entries
        .into_iter()
        .filter_map(|(key, value)| value.map(|value| (key, value)))
        .collect()
}

fn gpu_info(app: &HwApp) -> Option<GpuInfo> {
    if let Some(gpu) = app
        .summary
        .as_ref()
        .and_then(|summary| summary.primary_gpu())
    {
        return Some(GpuInfo {
            name: summary::clean(&gpu.name),
            // WMI 的 AdapterRAM 是 32 位字段，缺失时用 sysinfo 的读数补齐。
            memory: gpu
                .vram
                .or_else(|| sysinfo_vram(app, &gpu.name))
                .map(fmt_bytes),
            discrete: summary::is_discrete(&gpu.name),
        });
    }
    let gpu = app
        .gpus
        .iter()
        .max_by_key(|gpu| gpu.total_memory.unwrap_or(0))?;
    Some(GpuInfo {
        memory: gpu.total_memory.map(fmt_bytes),
        discrete: summary::is_discrete(&gpu.model),
        name: summary::clean(&gpu.model),
    })
}

/// 按名称在后台采集的显卡快照里找显存，找不到时取显存最大的那块。
fn sysinfo_vram(app: &HwApp, name: &str) -> Option<u64> {
    let target = name.to_uppercase();
    app.gpus
        .iter()
        .find(|gpu| {
            let model = gpu.model.to_uppercase();
            target.contains(&model) || model.contains(&target)
        })
        .or_else(|| {
            app.gpus
                .iter()
                .max_by_key(|gpu| gpu.total_memory.unwrap_or(0))
        })
        .and_then(|gpu| gpu.total_memory)
}

/// 磁盘的介质类型：平台采集到了就用它，否则退回 sysinfo 的判断。
fn disk_kind_label(app: &HwApp, disk: &summary::DiskDevice) -> String {
    disk.kind
        .clone()
        .unwrap_or_else(|| primary_disk_kind(app).to_string())
}

/// 系统盘的介质类型，取 sysinfo 对首个分区的判断。
fn primary_disk_kind(app: &HwApp) -> &'static str {
    app.disks()
        .first()
        .map(|disk| disk_kind(&disk.kind()))
        .unwrap_or("磁盘")
}

/// 内存条缺少插槽与型号时的占位说明。Mac 的内存焊在主板上，
/// 没有插槽编号，写成「插槽 1」会误导。
fn empty_slot_label(index: usize) -> String {
    if cfg!(target_os = "macos") {
        let _ = index;
        MEMORY_TITLE.to_string()
    } else {
        format!("插槽 {}", index + 1)
    }
}

fn fmt_wh(milliwatt_hours: u32) -> String {
    format!("{:.1} Wh", milliwatt_hours as f64 / 1000.0)
}

/// `值（补充）` 形式，任一侧为空时自动省略括号。
fn line(label: &str, value: &str, detail: &str) -> String {
    format!("{label}：{}", join(value, detail))
}

fn join(value: &str, detail: &str) -> String {
    match (value.trim(), detail.trim()) {
        ("", "") => "—".to_string(),
        ("", detail) => detail.to_string(),
        (value, "") => value.to_string(),
        (value, detail) => format!("{value}（{detail}）"),
    }
}

/// 导出与复制时的时间戳，用本机时区。
///
/// Windows 走 `GetLocalTime`，其余 Unix 走 `localtime_r`：之前这里是直接
/// 按 UTC 输出，导出的文件时间比本地时间差好几个小时。
fn now_text() -> String {
    #[cfg(windows)]
    {
        use windows::Win32::System::SystemInformation::GetLocalTime;
        let time = unsafe { GetLocalTime() };
        return format!(
            "{:04}-{:02}-{:02} {:02}:{:02}",
            time.wYear, time.wMonth, time.wDay, time.wHour, time.wMinute
        );
    }
    #[cfg(unix)]
    {
        let seconds = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|elapsed| elapsed.as_secs() as libc::time_t)
            .unwrap_or(0);
        // SAFETY: localtime_r 只写入调用方提供的 tm，线程安全。
        let mut local: libc::tm = unsafe { std::mem::zeroed() };
        if unsafe { libc::localtime_r(&seconds, &mut local) }.is_null() {
            return String::new();
        }
        return format!(
            "{:04}-{:02}-{:02} {:02}:{:02}",
            local.tm_year + 1900,
            local.tm_mon + 1,
            local.tm_mday,
            local.tm_hour,
            local.tm_min
        );
    }
    #[cfg(not(any(windows, unix)))]
    {
        let seconds = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|elapsed| elapsed.as_secs())
            .unwrap_or(0);
        crate::format::fmt_unix_utc(seconds)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn joins_value_and_detail() {
        assert_eq!(
            join("七彩虹 P16 23", "BIOS 1.07"),
            "七彩虹 P16 23（BIOS 1.07）"
        );
        assert_eq!(join("Intel i7-13620H", ""), "Intel i7-13620H");
        assert_eq!(join("", "只有补充"), "只有补充");
        assert_eq!(join("", ""), "—");
        assert_eq!(line("主板", "P16 23", ""), "主板：P16 23");
    }

    #[test]
    fn formats_timestamp() {
        let text = now_text();
        assert_eq!(text.len(), 16, "应为 YYYY-MM-DD HH:MM：{text}");
        assert_eq!(text.as_bytes()[4], b'-');
        assert_eq!(text.as_bytes()[10], b' ');
    }
}
