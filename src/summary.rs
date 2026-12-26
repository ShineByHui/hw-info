//! 整机明细：补齐 `sysinfo` 读不到的型号级信息。
//!
//! 处理器、内存容量、磁盘占用这些数据来自 `sysinfo`，但整机型号、内存条的
//! 厂商与频率、硬盘型号、独显显存、显示器面板与声卡等信息它并不提供。
//! 这些数据在 Windows 上来自 WMI（`crate::wmi` 直接调 COM 接口，不起
//! PowerShell 子进程），在 Linux 上来自 sysfs/procfs（`crate::linux`），
//! 在 macOS 上来自 system_profiler、sysctl 与 ioreg（`crate::macos`）。
//! 三个平台解析成同一个 [`Summary`] 供页面使用。
//!
//! 没有实现的平台 [`spawn`] 返回 `None`，页面会退回 `sysinfo` 与 DMI 的信息。

use std::sync::mpsc::{self, Receiver};

#[cfg(windows)]
use crate::wmi::Connection;

/// 一条内存条。
#[derive(Default, Clone)]
pub struct MemoryModule {
    /// 厂商原始名称，例如 `Crucial Technology`。
    pub vendor: Option<String>,
    /// 型号，例如 `CT16G56C46S5.M8G1`。
    pub part: Option<String>,
    /// 内存代数，例如 `DDR5`。
    pub generation: Option<String>,
    /// 标称频率（MHz）。
    pub rated_mhz: Option<u32>,
    /// 当前运行频率（MHz），主板降频时会低于标称值。
    pub actual_mhz: Option<u32>,
    /// 单条容量（字节）。
    pub size: Option<u64>,
    /// 插槽位置，例如 `Controller1-ChannelA-DIMM0`。
    pub slot: Option<String>,
}

impl MemoryModule {
    /// 厂商与代际信息，例如 `英睿达 DDR5-5600`。
    ///
    /// 主板把 SMBIOS 的厂商字段填成 `Unknown` 时，退回按料号前缀识别品牌。
    pub fn spec(&self) -> String {
        let mut parts: Vec<String> = Vec::new();
        let vendor = self
            .vendor
            .as_deref()
            .or_else(|| self.part.as_deref().and_then(part_vendor));
        if let Some(vendor) = vendor {
            parts.push(vendor_cn(vendor));
        }
        match (&self.generation, self.rated_mhz.or(self.actual_mhz)) {
            (Some(generation), Some(mhz)) => parts.push(format!("{generation}-{mhz}")),
            (Some(generation), None) => parts.push(generation.clone()),
            (None, Some(mhz)) => parts.push(format!("{mhz} MHz")),
            (None, None) => {}
        }
        parts.join(" ")
    }

    /// 规格摘要，例如 `英睿达 DDR5-5600 16.0 GB`。
    pub fn label(&self) -> String {
        match self.size {
            Some(size) => format!("{} {}", self.spec(), crate::format::fmt_bytes(size))
                .trim()
                .to_string(),
            None => self.spec(),
        }
    }
}

/// 一块物理磁盘。
#[derive(Default, Clone)]
pub struct DiskDevice {
    pub model: Option<String>,
    pub bytes: Option<u64>,
    /// WMI 报告的接口类型；NVMe 设备通常显示为 `SCSI`。
    pub interface: Option<String>,
    /// 介质类型（固态 / 机械），由平台各自判断。
    pub kind: Option<String>,
}

impl DiskDevice {
    pub fn label(&self) -> String {
        self.model
            .as_deref()
            .map(clean)
            .unwrap_or_else(|| "未知磁盘".to_string())
    }
}

/// 一块显卡。
#[derive(Default, Clone)]
pub struct GpuDevice {
    pub name: String,
    pub driver: Option<String>,
    /// 当前输出分辨率，例如 `2560x1600`。
    pub resolution: Option<String>,
    /// 当前刷新率（Hz）。
    pub refresh_hz: Option<u32>,
    /// 显存（字节）。WMI 的 `AdapterRAM` 是 32 位字段，显存大于 4 GB 会溢出，
    /// 因此这里留空，由页面用 `sysinfo` 的读数补齐。
    pub vram: Option<u64>,
}

/// 当前输出模式：分辨率与刷新率。
#[derive(Default, Clone)]
pub struct DisplayMode {
    /// 例如 `2560×1600`。
    pub resolution: String,
    /// 例如 `165`。
    pub refresh_hz: Option<u32>,
}

impl DisplayMode {
    /// 展示文本，例如 `2560×1600 · 165 Hz`。
    pub fn label(&self) -> String {
        match self.refresh_hz {
            Some(hz) => format!("{} · {hz} Hz", self.resolution),
            None => self.resolution.clone(),
        }
    }
}

/// 电池状态。台式机或读取失败时为 `None`。
#[derive(Default, Clone)]
pub struct Battery {
    /// 剩余电量百分比。
    pub charge: Option<u32>,
    /// 满充容量（mWh）。
    pub full_mwh: Option<u32>,
    /// 设计容量（mWh）。部分机型固件不通过 WMI 暴露。
    pub design_mwh: Option<u32>,
    /// 已充放循环次数。
    pub cycles: Option<u32>,
    /// 是否已接通电源。
    pub on_ac: bool,
}

impl Battery {
    /// 容量损耗百分比；取不到设计容量时为 `None`。
    pub fn wear(&self) -> Option<f64> {
        let design = self.design_mwh? as f64;
        let full = self.full_mwh? as f64;
        if design <= 0.0 || full <= 0.0 || full >= design {
            return None;
        }
        Some((1.0 - full / design) * 100.0)
    }
}

/// 一台显示器。
#[derive(Default, Clone)]
pub struct Monitor {
    /// EDID 厂商码，例如 `BOE`。
    pub vendor: Option<String>,
    /// 面板型号，例如 `BOE0A1F`。
    pub id: Option<String>,
    /// 屏幕对角线长度（英寸），由 EDID 的物理尺寸换算。
    pub inch: Option<f32>,
}

impl Monitor {
    pub fn label(&self) -> String {
        let vendor = self
            .vendor
            .as_deref()
            .map(vendor_cn)
            .unwrap_or_else(|| "未知厂商".to_string());
        match &self.id {
            Some(id) => format!("{vendor} {id}"),
            None => vendor,
        }
    }
}

/// 一块声卡。
#[derive(Default, Clone)]
pub struct SoundDevice {
    pub name: String,
    pub vendor: Option<String>,
}

impl SoundDevice {
    /// 设备名，把厂商英文名换成中文写法，例如 `瑞昱 High Definition Audio`。
    pub fn label(&self) -> String {
        let name = clean(&self.name);
        match &self.vendor {
            Some(vendor) => {
                let localized = vendor_cn(vendor);
                let raw = vendor.trim();
                if localized != raw && !localized.is_empty() {
                    name.replace(raw, &localized)
                } else {
                    name
                }
            }
            None => name,
        }
    }
}

/// 一个网络适配器。
#[derive(Default, Clone)]
pub struct NetAdapter {
    pub name: String,
    pub mac: Option<String>,
    pub connection: Option<String>,
    /// 协商速率（bit/s）。链路未连通时为空。
    pub speed_bps: Option<u64>,
    /// 是否已在系统中启用（不代表已连上网络）。
    pub enabled: bool,
    /// 链路是否连通；平台取不到时为 `None`。
    pub link_up: Option<bool>,
    /// 驱动声明的硬件最高速率（bit/s），链路断开时也能读到。
    pub max_speed_bps: Option<u64>,
}

impl NetAdapter {
    /// 去掉 Windows 为同名设备追加的 `#2` 后缀。
    pub fn label(&self) -> String {
        let name = clean(&self.name);
        match name.rfind(" #") {
            Some(index) if name[index + 2..].chars().all(|c| c.is_ascii_digit()) => {
                name[..index].to_string()
            }
            _ => name,
        }
    }

    /// 无线网卡（按名称或连接名判断）；其余按有线网卡展示。
    pub fn is_wireless(&self) -> bool {
        let text = format!(
            "{} {}",
            self.name,
            self.connection.as_deref().unwrap_or_default()
        )
        .to_uppercase();
        ["WLAN", "WI-FI", "WIFI", "WIRELESS", "802.11", "AIRPORT", "无线"]
            .iter()
            .any(|keyword| text.contains(keyword))
    }

    /// 「无线网卡」/「有线网卡」。
    pub fn kind_label(&self) -> &'static str {
        if self.is_wireless() {
            "无线网卡"
        } else {
            "有线网卡"
        }
    }

    /// 链路是否已连通（已启用且网线/对端正常）。
    pub fn is_connected(&self) -> bool {
        self.enabled && self.link_up == Some(true)
    }

    /// 展示用状态：已连接 / 未连接 / 已禁用 / 已启用。
    pub fn status_label(&self) -> &'static str {
        if !self.enabled {
            "已禁用"
        } else {
            match self.link_up {
                Some(true) => "已连接",
                Some(false) => "未连接",
                None => "已启用",
            }
        }
    }
}

/// 一台机器的型号级明细。
#[derive(Default, Clone)]
pub struct Summary {
    pub system_vendor: Option<String>,
    pub system_model: Option<String>,
    pub system_type: Option<String>,
    /// `Win32_ComputerSystem.PCSystemType`：1 台式机、2 笔记本、3 工作站等。
    pub chassis: Option<u32>,
    pub board_vendor: Option<String>,
    pub board_name: Option<String>,
    pub bios_vendor: Option<String>,
    pub bios_version: Option<String>,
    pub bios_date: Option<String>,
    pub os_caption: Option<String>,
    pub os_build: Option<String>,
    /// 累积更新号（UBR），与主版本号拼成完整版本，例如 `26300.9711`。
    pub os_ubr: Option<String>,
    /// 功能更新代号，例如 `26H2`。
    pub os_display_version: Option<String>,
    /// 内核版本（Linux），Windows 上没有这个概念。
    pub os_kernel: Option<String>,
    pub os_arch: Option<String>,
    pub memory: Vec<MemoryModule>,
    pub primary_disk: Option<DiskDevice>,
    pub disks: Vec<DiskDevice>,
    pub gpus: Vec<GpuDevice>,
    pub monitors: Vec<Monitor>,
    pub sounds: Vec<SoundDevice>,
    pub nets: Vec<NetAdapter>,
    pub battery: Option<Battery>,
}

impl Summary {
    /// 整机名称，例如 `七彩虹 P16 23`。
    pub fn machine(&self) -> String {
        let vendor = self.system_vendor.as_deref().map(vendor_cn);
        let model = self
            .system_model
            .as_deref()
            .or(self.system_type.as_deref())
            .map(clean);
        match (vendor, model) {
            (Some(vendor), Some(model)) => {
                let raw = self.system_vendor.as_deref().unwrap_or_default();
                // 厂商名有时已经包含在型号里，避免重复拼接；苹果的型号名
                // （MacBook Pro）本身自带品牌，也不再加「苹果」。
                if raw.eq_ignore_ascii_case("APPLE")
                    || model.to_uppercase().contains(&raw.to_uppercase())
                {
                    model
                } else {
                    format!("{vendor} {model}")
                }
            }
            (Some(vendor), None) => vendor,
            (None, Some(model)) => model,
            (None, None) => "未知机型".to_string(),
        }
    }

    /// 机箱类型的中文名称。
    pub fn chassis_label(&self) -> &'static str {
        match self.chassis {
            Some(1) => "台式机",
            Some(2) => "笔记本电脑",
            Some(3) => "工作站",
            Some(4 | 5 | 6 | 7) => "服务器",
            Some(8) => "平板电脑",
            _ => "计算机",
        }
    }

    /// 操作系统名称，例如 `Windows 11 专业版 64 位`。
    pub fn os_label(&self) -> Option<String> {
        let caption = self.os_caption.as_deref()?;
        let mut text = caption.trim_start_matches("Microsoft ").to_string();
        // 版本代号按从长到短替换，避免 `Pro` 抢先匹配 `Pro for Workstations`。
        for (en, cn) in [
            ("Pro for Workstations", "专业工作站版"),
            ("Enterprise", "企业版"),
            ("Education", "教育版"),
            ("Pro", "专业版"),
            ("Home", "家庭版"),
        ] {
            if text.ends_with(en) {
                text.truncate(text.len() - en.len());
                text.push_str(cn);
                break;
            }
        }
        let arch = self.os_arch.as_deref().unwrap_or("").replace("-bit", " 位");
        let arch = arch.trim();
        Some(if arch.is_empty() {
            text.trim().to_string()
        } else {
            format!("{} {}", text.trim(), arch)
        })
    }

    /// 完整版本号，例如 `26300.9711 (26H2)`；Linux 上退化成 `内核 6.14.0`。
    pub fn os_build_detail(&self) -> Option<String> {
        if let Some(build) = &self.os_build {
            let mut text = match &self.os_ubr {
                Some(ubr) => format!("{build}.{ubr}"),
                None => build.clone(),
            };
            if let Some(display) = &self.os_display_version {
                text.push_str(&format!(" ({display})"));
            }
            return Some(text);
        }
        self.os_kernel
            .as_ref()
            .map(|kernel| format!("内核 {kernel}"))
    }

    /// 主板名称，例如 `七彩虹 P16 23`。
    pub fn board_label(&self) -> Option<String> {
        let name = self.board_name.as_deref().map(clean)?;
        Some(match self.board_vendor.as_deref() {
            Some(vendor) => format!("{} {}", vendor_cn(vendor), name),
            None => name,
        })
    }

    /// 优先展示的显卡：排除虚拟显示适配器，独显优先。
    pub fn primary_gpu(&self) -> Option<&GpuDevice> {
        let real: Vec<&GpuDevice> = self
            .gpus
            .iter()
            .filter(|gpu| !is_virtual_gpu(&gpu.name))
            .collect();
        real.iter()
            .find(|gpu| is_discrete(&gpu.name))
            .or_else(|| real.first())
            .copied()
    }

    /// 优先展示的声卡：跳过虚拟声卡与音频增强器。
    pub fn primary_sound(&self) -> Option<&SoundDevice> {
        let real: Vec<&SoundDevice> = self
            .sounds
            .iter()
            .filter(|sound| !is_virtual_sound(&sound.name))
            .collect();
        real.iter()
            .find(|sound| sound.name.to_uppercase().contains("REALTEK"))
            .or_else(|| real.first())
            .copied()
    }

    /// 全部物理网卡（有线与无线），跳过虚拟网卡与蓝牙网络。
    pub fn net_adapters(&self) -> Vec<&NetAdapter> {
        self.nets
            .iter()
            .filter(|net| !is_virtual_net(&net.name))
            .collect()
    }

    /// 优先展示的网卡：已连接的优先，其次已启用且不是虚拟网卡。
    pub fn primary_net(&self) -> Option<&NetAdapter> {
        let real = self.net_adapters();
        real.iter()
            .find(|net| net.is_connected())
            .or_else(|| real.iter().find(|net| net.enabled))
            .or_else(|| real.first())
            .copied()
    }

    /// 所有显卡中最合适的输出模式：分辨率最高，并带上刷新率。
    ///
    /// 输出模式通常由集显上报，独显那一项往往是空的，因此不能只看主显卡。
    pub fn display(&self) -> Option<DisplayMode> {
        self.gpus
            .iter()
            .filter_map(|gpu| {
                let resolution = gpu.resolution.as_ref()?;
                let (width, height) = resolution.split_once('x')?;
                let area = width.parse::<u32>().ok()? * height.parse::<u32>().ok()?;
                Some((area, resolution.replace('x', "×"), gpu.refresh_hz))
            })
            .max_by_key(|(area, _, _)| *area)
            .map(|(_, resolution, refresh_hz)| DisplayMode {
                resolution,
                refresh_hz,
            })
    }

    /// 转成主板与固件的展示结构，供 `dmi` 缺失的平台复用。
    pub fn to_dmi(&self) -> Option<crate::dmi::DmiInfo> {
        if self.board_name.is_none() && self.bios_version.is_none() {
            return None;
        }
        Some(crate::dmi::DmiInfo {
            system_vendor: self.system_vendor.clone(),
            product_name: self.system_model.clone(),
            product_version: self.system_type.clone(),
            product_family: None,
            board_vendor: self.board_vendor.clone(),
            board_name: self.board_name.clone(),
            board_version: None,
            bios_vendor: self.bios_vendor.clone(),
            bios_version: self.bios_version.clone(),
            bios_date: self.bios_date.clone(),
        })
    }
}

/// 后台采集整机明细。有平台实现的系统返回结果通道，其余返回 `None`。
///
/// WMI 查询与 system_profiler 都是同步的，全部跑完约 1～2 秒（macOS 合并查询
/// 实测约 0.3 秒），因此放在后台线程：界面先渲染，结果到了再刷新一帧。
/// Linux 上只是读若干 sysfs 文件，但同样不必阻塞首帧。
pub fn spawn() -> Option<Receiver<Summary>> {
    if !cfg!(any(windows, target_os = "linux", target_os = "macos")) {
        return None;
    }
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        if let Some(summary) = collect() {
            let _ = tx.send(summary);
        }
    });
    Some(rx)
}

#[cfg(windows)]
fn collect() -> Option<Summary> {
    let cim = Connection::open("ROOT\\CIMV2")?;
    let monitor_ns = Connection::open("ROOT\\WMI");

    let computer = first(&cim, "SELECT * FROM Win32_ComputerSystem");
    let product = first(&cim, "SELECT * FROM Win32_ComputerSystemProduct");
    let board = first(&cim, "SELECT * FROM Win32_BaseBoard");
    let bios = first(&cim, "SELECT * FROM Win32_BIOS");
    let os = first(&cim, "SELECT * FROM Win32_OperatingSystem");

    let system_vendor = computer
        .as_ref()
        .and_then(|row| value(row.text("Manufacturer")));
    let system_model = computer
        .as_ref()
        .and_then(|row| value(row.text("Model")))
        .or_else(|| product.as_ref().and_then(|row| value(row.text("Name"))));

    let (system_vendor, system_model) = (system_vendor, system_model);

    let memory: Vec<MemoryModule> = cim
        .query("SELECT * FROM Win32_PhysicalMemory")
        .iter()
        .map(|row| {
            let part = value(row.text("PartNumber"));
            MemoryModule {
                rated_mhz: rated_speed(part.as_deref(), row.u32("Speed")),
                actual_mhz: row.u32("ConfiguredClockSpeed"),
                vendor: value(row.text("Manufacturer")),
                generation: row
                    .u32("SMBIOSMemoryType")
                    .and_then(memory_generation)
                    .map(str::to_string),
                size: row.u64("Capacity"),
                slot: value(row.text("DeviceLocator")),
                part,
            }
        })
        .collect();

    let disks: Vec<DiskDevice> = cim
        .query("SELECT * FROM Win32_DiskDrive")
        .iter()
        .map(|row| DiskDevice {
            model: value(row.text("Model")),
            bytes: row.u64("Size"),
            interface: value(row.text("InterfaceType")),
            kind: None,
        })
        .collect();
    // 系统盘优先，取不到关联关系时退回容量最大的那块。
    let primary_disk = primary_disk_index(&cim)
        .and_then(|index| {
            first(
                &cim,
                &format!("SELECT * FROM Win32_DiskDrive WHERE Index = {index}"),
            )
        })
        .map(|row| DiskDevice {
            model: value(row.text("Model")),
            bytes: row.u64("Size"),
            interface: value(row.text("InterfaceType")),
            kind: None,
        })
        .or_else(|| {
            disks
                .iter()
                .max_by_key(|disk| disk.bytes.unwrap_or(0))
                .cloned()
        });

    let mut gpus: Vec<GpuDevice> = cim
        .query("SELECT * FROM Win32_VideoController")
        .iter()
        .filter_map(|row| {
            let name = value(row.text("Name"))?;
            Some(GpuDevice {
                name,
                driver: value(row.text("DriverVersion")),
                resolution: match (
                    row.u32("CurrentHorizontalResolution"),
                    row.u32("CurrentVerticalResolution"),
                ) {
                    (Some(width), Some(height)) => Some(format!("{width}x{height}")),
                    _ => None,
                },
                refresh_hz: row.u32("CurrentRefreshRate"),
                // WMI 的 AdapterRAM 是 32 位，显存另从注册表读 64 位值。
                vram: None,
            })
        })
        .collect();
    let vram = crate::wmi::gpu_memory();
    for gpu in &mut gpus {
        gpu.vram = vram
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case(&gpu.name))
            .map(|(_, bytes)| *bytes);
    }

    let sounds: Vec<SoundDevice> = cim
        .query("SELECT * FROM Win32_SoundDevice")
        .iter()
        .filter_map(|row| {
            Some(SoundDevice {
                name: value(row.text("Name"))?,
                vendor: value(row.text("Manufacturer")),
            })
        })
        .collect();

    // 管理状态（是否禁用）与链路状态（是否插线/对端响应）要分开看：
    // `Win32_NetworkAdapter.NetEnabled` 在网线未插时也是 False，不能据此判断「已禁用」。
    // `MSFT_NetAdapter` 提供 InterfaceAdminStatus（1=启用、2=禁用）与
    // MediaConnectState（1=已连接、2=未连接）。
    let net_states: std::collections::HashMap<String, (Option<bool>, Option<bool>, Option<u64>)> =
        Connection::open("ROOT\\StandardCimv2")
            .map(|ns| {
                ns.query("SELECT * FROM MSFT_NetAdapter")
                    .iter()
                    .filter_map(|row| {
                        let description = row.text("InterfaceDescription")?.to_ascii_uppercase();
                        let admin_up = row
                            .u32("InterfaceAdminStatus")
                            .map(|status| status == 1);
                        let link_up = row.u32("MediaConnectState").map(|status| status == 1);
                        let speed = row.u64("Speed").filter(|speed| *speed > 0);
                        Some((description, (admin_up, link_up, speed)))
                    })
                    .collect()
            })
            .unwrap_or_default();

    let net_max_speeds: std::collections::HashMap<String, u64> = crate::wmi::net_max_speeds()
        .into_iter()
        .map(|(description, speed)| (description.to_ascii_uppercase(), speed))
        .collect();

    let mut nets: Vec<NetAdapter> = cim
        .query("SELECT * FROM Win32_NetworkAdapter WHERE PhysicalAdapter = TRUE")
        .iter()
        .filter_map(|row| {
            let name = value(row.text("Name"))?;
            let state = net_states.get(&name.to_ascii_uppercase());
            let admin_up = state.and_then(|(admin, _, _)| *admin);
            let link_up = state.and_then(|(_, link, _)| *link);
            let enabled = admin_up.unwrap_or_else(|| row.boolean("NetEnabled").unwrap_or(false));
            let speed_bps = if link_up == Some(false) {
                None
            } else {
                state
                    .and_then(|(_, _, speed)| *speed)
                    .or_else(|| row.u64("Speed"))
            };
            // 驱动描述不含 `#2` 这类实例后缀，匹配前先去掉。
            let driver_key = name
                .split(" #")
                .next()
                .unwrap_or(&name)
                .to_ascii_uppercase();
            let max_speed_bps = net_max_speeds.get(&driver_key).copied();
            Some(NetAdapter {
                name,
                mac: value(row.text("MACAddress")),
                connection: value(row.text("NetConnectionID")),
                speed_bps,
                enabled,
                link_up,
                max_speed_bps,
            })
        })
        .collect();
    // 已连接的排前面，其次已启用；驱动重装后 WMI 可能保留同名残影（`#2`），按名称去重。
    nets.sort_by(|a, b| {
        b.is_connected()
            .cmp(&a.is_connected())
            .then_with(|| b.enabled.cmp(&a.enabled))
            .then_with(|| a.name.cmp(&b.name))
    });
    let mut seen = std::collections::HashSet::new();
    nets.retain(|net| seen.insert(net.label()));

    let monitors = monitor_ns.as_ref().map(monitors).unwrap_or_default();
    let battery = battery(&cim, monitor_ns.as_ref());

    // 系统根目录随环境变化，读取当前系统盘的版本号与补丁号。
    const VERSION_KEY: &str = "SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion";
    let os_build = os.as_ref().and_then(|row| value(row.text("BuildNumber")));
    let os_ubr = crate::wmi::reg_u32(VERSION_KEY, "UBR").map(|ubr| ubr.to_string());
    let os_display_version = crate::wmi::reg_string(VERSION_KEY, "DisplayVersion");

    if computer.is_none() && os.is_none() && gpus.is_empty() {
        return None;
    }

    Some(Summary {
        system_vendor,
        system_model,
        system_type: computer
            .as_ref()
            .and_then(|row| value(row.text("SystemType"))),
        chassis: computer
            .as_ref()
            .and_then(|row| row.u32("PCSystemType"))
            .filter(|value| *value > 0),
        board_vendor: board
            .as_ref()
            .and_then(|row| value(row.text("Manufacturer"))),
        board_name: board.as_ref().and_then(|row| value(row.text("Product"))),
        bios_vendor: bios
            .as_ref()
            .and_then(|row| value(row.text("Manufacturer"))),
        bios_version: bios
            .as_ref()
            .and_then(|row| value(row.text("SMBIOSBIOSVersion"))),
        bios_date: bios.as_ref().and_then(|row| {
            // 自动化接口可能返回 VT_DATE，也可能返回 CIM 时间字符串。
            row.cim_date("ReleaseDate")
                .or_else(|| row.date("ReleaseDate").and_then(ole_date))
        }),
        os_caption: os.as_ref().and_then(|row| value(row.text("Caption"))),
        os_build,
        os_ubr,
        os_display_version,
        // 内核版本是 Linux 的概念，Windows 上一直为 None；
        // 这个字段漏填过一次，导致 Windows 目标的字面量编译不过。
        os_kernel: None,
        os_arch: os
            .as_ref()
            .and_then(|row| value(row.text("OSArchitecture"))),
        memory,
        primary_disk,
        disks,
        gpus,
        monitors,
        sounds,
        nets,
        battery,
    })
}

#[cfg(target_os = "linux")]
fn collect() -> Option<Summary> {
    crate::linux::collect()
}

#[cfg(target_os = "macos")]
fn collect() -> Option<Summary> {
    crate::macos::collect()
}

#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
fn collect() -> Option<Summary> {
    None
}

/// 取查询结果的第一条。
#[cfg(windows)]
fn first(connection: &Connection, wql: &str) -> Option<crate::wmi::Row> {
    connection.query(wql).into_iter().next()
}

/// 系统盘所在的物理磁盘序号。
#[cfg(windows)]
fn primary_disk_index(connection: &Connection) -> Option<u32> {
    let system_drive = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".to_string());
    for row in connection.query("SELECT * FROM Win32_LogicalDiskToPartition") {
        // 关联类的属性是 CIM 引用，形如
        // \\PC\root\cimv2:Win32_LogicalDisk.DeviceID="C:"
        let Some(logical) = row.text("Dependent") else {
            continue;
        };
        if !logical.contains(&format!("DeviceID=\"{system_drive}\"")) {
            continue;
        }
        let Some(partition) = row.text("Antecedent") else {
            continue;
        };
        // 分区引用里带物理磁盘序号：DeviceID="Disk #0, Partition #1"
        let index = partition
            .split("Disk #")
            .nth(1)
            .and_then(|rest| rest.split([',', '"']).next())
            .and_then(|index| index.parse().ok());
        if index.is_some() {
            return index;
        }
    }
    None
}

/// 显示器列表：EDID 的型号在 `WmiMonitorID`，物理尺寸在另一个类里。
#[cfg(windows)]
fn monitors(namespace: &Connection) -> Vec<Monitor> {
    let inches: Vec<Option<f32>> = namespace
        .query("SELECT * FROM WmiMonitorBasicDisplayParams")
        .iter()
        .map(|row| {
            monitor_inch(
                row.u32("MaxHorizontalImageSize"),
                row.u32("MaxVerticalImageSize"),
            )
        })
        .collect();

    namespace
        .query("SELECT * FROM WmiMonitorID")
        .iter()
        .enumerate()
        .map(|(index, row)| {
            let id = row
                .text("InstanceName")
                .and_then(|instance| monitor_id(&instance));
            Monitor {
                vendor: id.as_deref().map(|id| id.chars().take(3).collect()),
                id,
                inch: inches.get(index).copied().flatten(),
            }
        })
        .collect()
}

/// 从 `DISPLAY\BOE0A1F\5&2e6...` 里取出面板型号。
#[cfg(any(windows, test))]
fn monitor_id(instance: &str) -> Option<String> {
    let id = instance.split('\\').nth(1)?.trim();
    let id = id.split('_').next().unwrap_or(id).trim();
    (!id.is_empty()).then(|| id.to_string())
}

/// EDID 用厘米记录可视区域宽高，换算成对角线英寸。
#[cfg(any(windows, target_os = "linux", test))]
pub(crate) fn monitor_inch(width_cm: Option<u32>, height_cm: Option<u32>) -> Option<f32> {
    let (width, height) = (width_cm? as f32, height_cm? as f32);
    if width <= 0.0 || height <= 0.0 {
        return None;
    }
    let inch = (width * width + height * height).sqrt() / 2.54;
    (inch > 5.0).then(|| (inch * 10.0).round() / 10.0)
}

/// 电池状态；满充与设计容量分散在 `root\wmi` 的几个类里。
#[cfg(windows)]
fn battery(cim: &Connection, namespace: Option<&Connection>) -> Option<Battery> {
    let row = first(cim, "SELECT * FROM Win32_Battery")?;
    let wmi_value = |class: &str, property: &str| {
        namespace
            .and_then(|namespace| first(namespace, &format!("SELECT * FROM {class}")))
            .and_then(|row| row.u32(property))
            .filter(|value| *value > 0)
    };
    Some(Battery {
        charge: row.u32("EstimatedChargeRemaining"),
        full_mwh: row
            .u32("FullChargeCapacity")
            .filter(|value| *value > 0)
            .or_else(|| wmi_value("BatteryFullChargedCapacity", "FullChargedCapacity")),
        design_mwh: row
            .u32("DesignCapacity")
            .filter(|value| *value > 0)
            .or_else(|| wmi_value("BatteryStaticData", "DesignedCapacity")),
        cycles: wmi_value("BatteryCycleCount", "CycleCount"),
        on_ac: row.u32("BatteryStatus") == Some(2),
    })
}

/// OLE 自动化日期（1899-12-30 起的天数）转成 `YYYY-MM-DD`。
#[cfg(any(windows, test))]
fn ole_date(days: f64) -> Option<String> {
    if !days.is_finite() || days <= 0.0 {
        return None;
    }
    let unix_days = (days - 25_569.0).floor() as i64;
    let (year, month, day) = crate::format::civil_from_days(unix_days);
    Some(format!("{year:04}-{month:02}-{day:02}"))
}

/// SMBIOS 内存类型码。
#[cfg(any(windows, target_os = "linux", test))]
pub(crate) fn memory_generation(code: u32) -> Option<&'static str> {
    Some(match code {
        20 => "DDR",
        21 | 22 => "DDR2",
        24 => "DDR3",
        26 => "DDR4",
        27 => "LPDDR",
        28 => "LPDDR2",
        29 => "LPDDR3",
        30 => "LPDDR4",
        34 => "DDR5",
        35 => "LPDDR5",
        _ => return None,
    })
}

/// 过滤固件常见的占位符，例如 `Not Applicable`、`Default string`。
#[cfg(any(windows, target_os = "linux", test))]
pub(crate) fn value(text: Option<String>) -> Option<String> {
    const PLACEHOLDERS: [&str; 9] = [
        "None",
        "Not Applicable",
        "Not Specified",
        "Unknown",
        "To Be Filled By O.E.M.",
        "Default string",
        "System Product Name",
        "System Version",
        "OEM",
    ];
    let text = text?;
    let text = text.trim();
    if text.is_empty()
        || PLACEHOLDERS
            .iter()
            .any(|item| item.eq_ignore_ascii_case(text))
    {
        None
    } else {
        Some(text.to_string())
    }
}

/// WMI 的 `Speed` 只反映内存当前的时钟，主板降频时会低于标称值。
/// 英睿达 / 美光的 `CT` 系列型号把标称频率编码在型号里
/// （`CT16G56C46S5` 中的 `56` 即 5600），据此还原标称值。
#[cfg(any(windows, test))]
fn rated_speed(part: Option<&str>, reported: Option<u32>) -> Option<u32> {
    if let Some(part) = part {
        let upper = part.to_uppercase();
        if let Some(rest) = upper.strip_prefix("CT") {
            if let Some(capacity_end) = rest.find('G') {
                let digits: String = rest[capacity_end + 1..]
                    .chars()
                    .take_while(char::is_ascii_digit)
                    .collect();
                if digits.len() >= 2 {
                    if let Ok(code) = digits[..2].parse::<u32>() {
                        let mhz = code * 100;
                        if (1600..=12800).contains(&mhz) {
                            return Some(mhz);
                        }
                    }
                }
            }
        }
    }
    reported
}

/// 去掉注册商标标记与多余空格，让型号读起来干净一些。
pub fn clean(name: &str) -> String {
    let mut text = name
        .replace("(R)", "")
        .replace("(r)", "")
        .replace("(TM)", "")
        .replace("(tm)", "")
        .replace(['®', '™'], "");
    while text.contains("  ") {
        text = text.replace("  ", " ");
    }
    text.trim().to_string()
}

/// 厂商字段缺失时按规格料号前缀兜底识别内存品牌。
///
/// 部分主板（如微星 PRO B650M-E）的 SMBIOS 内存条 `Manufacturer` 直接填
/// `Unknown`，SPD 里的真实模组厂商名没有被转写过来；这时只能靠料号前缀判断。
/// 只收录能确认归属的前缀，拿不准的一律返回 `None`，不猜品牌。
pub fn part_vendor(part: &str) -> Option<&'static str> {
    let upper = part.trim().to_ascii_uppercase();
    const PREFIXES: [(&str, &str); 2] = [
        // 西安紫光国芯（UniIC / 云彣 UniWhen）的模组料号，如 UWA16GU03APA-56。
        ("UWA", "紫光国芯"),
        // 英睿达（Crucial）CT 系列，如 CT16G56C46S5.M8G1。
        ("CT", "英睿达"),
    ];
    PREFIXES
        .iter()
        .find(|(prefix, _)| upper.starts_with(prefix))
        .map(|(_, vendor)| *vendor)
}

/// 常见厂商的中文名，未知时原样返回。
pub fn vendor_cn(vendor: &str) -> String {
    let key = vendor.trim().to_ascii_uppercase();
    let name = match key.as_str() {
        "COLORFUL" | "COLORFUL TECHNOLOGY" => "七彩虹",
        "XI'AN UNIIC SEMICONDUCTORS" | "UNIIC" | "UNIWHEN" | "紫光国芯" => "紫光国芯",
        // APP 是 EDID 里的 PnP 厂商码，苹果显示器用它。
        "APPLE" | "APPLE INC." | "APP" => "苹果",
        "INTEL" | "INTEL(R) CORPORATION" | "GENUINEINTEL" => "英特尔",
        "REALTEK" | "REALTEK SEMICONDUCTOR" => "瑞昱",
        "CRUCIAL" | "CRUCIAL TECHNOLOGY" => "英睿达",
        "MICRON" | "MICRON TECHNOLOGY" => "美光",
        "BOE" | "BOE TECHNOLOGY" => "京东方",
        "INSYDE CORP." | "INSYDE" => "系微",
        "SAMSUNG" | "SAMSUNG ELECTRONICS" => "三星",
        "SK HYNIX" | "HYNIX" => "SK 海力士",
        "KINGSTON" => "金士顿",
        "WESTERN DIGITAL" | "WDC" => "西部数据",
        "SEAGATE" => "希捷",
        "KIOXIA" | "TOSHIBA" => "铠侠",
        "AUO" | "AU OPTRONICS" => "友达",
        "LGD" | "LG DISPLAY" => "LG Display",
        "CSOT" | "CSO" => "华星光电",
        "HKC" => "惠科",
        "INNOLUX" | "INX" => "群创",
        "TIANMA" | "TMX" => "天马",
        "SHARP" => "夏普",
        _ => return clean(vendor),
    };
    name.to_string()
}

/// 独立显卡的粗略判断，用于顶部标签。
pub fn is_discrete(name: &str) -> bool {
    let upper = name.to_ascii_uppercase();
    ["NVIDIA", "GEFORCE", "RADEON", "AMD", "ARC"]
        .iter()
        .any(|keyword| upper.contains(keyword))
        && !is_virtual_gpu(name)
}

fn is_virtual_gpu(name: &str) -> bool {
    let upper = name.to_ascii_uppercase();
    ["VIRTUAL", "BASIC DISPLAY", "REMOTE", "MIRROR", "GAMEVIEWER"]
        .iter()
        .any(|keyword| upper.contains(keyword))
}

pub fn is_virtual_sound(name: &str) -> bool {
    let upper = name.to_ascii_uppercase();
    [
        "VIRTUAL",
        "虚拟",
        "FXSOUND",
        "STEAM STREAMING",
        "BLUETOOTH",
        "蓝牙",
    ]
    .iter()
    .any(|keyword| upper.contains(keyword))
}

fn is_virtual_net(name: &str) -> bool {
    let upper = name.to_ascii_uppercase();
    [
        "TAP-WINDOWS",
        "TAP-",
        "VIRTUAL",
        "BLUETOOTH",
        "蓝牙",
        "LOOPBACK",
        "VPN",
        "WAN MINIPORT",
        "TUNNEL",
        "WIREGUARD",
        "ZEROTIER",
        "HYPER-V",
        "VMWARE",
        "VIRTUALBOX",
        "DOCKER",
        "PSEUDO",
    ]
    .iter()
    .any(|keyword| upper.contains(keyword))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn infers_rated_speed_from_crucial_part_number() {
        assert_eq!(
            rated_speed(Some("CT16G56C46S5.M8G1"), Some(5200)),
            Some(5600)
        );
        assert_eq!(rated_speed(Some("M471A1K43DB1"), Some(3200)), Some(3200));
        assert_eq!(rated_speed(None, Some(4800)), Some(4800));
    }

    #[test]
    fn picks_discrete_gpu_and_localizes_vendor() {
        let summary = Summary {
            gpus: vec![
                GpuDevice {
                    name: "GameViewer Virtual Display Adapter".to_string(),
                    ..Default::default()
                },
                GpuDevice {
                    name: "Intel(R) UHD Graphics".to_string(),
                    ..Default::default()
                },
                GpuDevice {
                    name: "NVIDIA GeForce RTX 4060 Laptop GPU".to_string(),
                    ..Default::default()
                },
            ],
            system_vendor: Some("COLORFUL".to_string()),
            system_model: Some("P16 23".to_string()),
            chassis: Some(2),
            ..Default::default()
        };
        assert!(summary.primary_gpu().unwrap().name.contains("RTX 4060"));
        assert_eq!(summary.machine(), "七彩虹 P16 23");
        assert_eq!(summary.chassis_label(), "笔记本电脑");
    }

    #[test]
    fn keeps_apple_model_without_brand_prefix() {
        let summary = Summary {
            system_vendor: Some("Apple".to_string()),
            system_model: Some("MacBook Pro (M2)".to_string()),
            ..Default::default()
        };
        assert_eq!(summary.machine(), "MacBook Pro (M2)");
    }

    #[test]
    fn localizes_os_caption_and_build() {
        let summary = Summary {
            os_caption: Some("Microsoft Windows 11 Pro".to_string()),
            os_arch: Some("64 位".to_string()),
            os_build: Some("26300".to_string()),
            os_ubr: Some("9711".to_string()),
            os_display_version: Some("26H2".to_string()),
            ..Default::default()
        };
        assert_eq!(
            summary.os_label().as_deref(),
            Some("Windows 11 专业版 64 位")
        );
        assert_eq!(
            summary.os_build_detail().as_deref(),
            Some("26300.9711 (26H2)")
        );
    }

    #[test]
    fn parses_monitor_id_and_size() {
        assert_eq!(
            monitor_id("DISPLAY\\BOE0A1F\\5&2e6b1c9d&0&UID4352"),
            Some("BOE0A1F".to_string())
        );
        assert_eq!(monitor_inch(Some(34), Some(21)), Some(15.7));
        assert_eq!(monitor_inch(None, Some(21)), None);
    }

    #[test]
    fn converts_ole_date() {
        // 2023-07-24 的 OLE 日期是 45131。
        assert_eq!(ole_date(45_131.0).as_deref(), Some("2023-07-24"));
        assert_eq!(ole_date(0.0), None);
    }

    #[test]
    fn filters_firmware_placeholders() {
        assert_eq!(value(Some("Not Applicable".to_string())), None);
        assert_eq!(value(Some("   ".to_string())), None);
        assert_eq!(
            value(Some("  COLORFUL  ".to_string())).as_deref(),
            Some("COLORFUL")
        );
    }

    #[test]
    fn maps_smbios_memory_type() {
        assert_eq!(memory_generation(34), Some("DDR5"));
        assert_eq!(memory_generation(26), Some("DDR4"));
        assert_eq!(memory_generation(99), None);
    }

    #[test]
    fn infers_memory_vendor_from_part_number() {
        // 微星 PRO B650M-E 把这条紫光国芯 DDR5 的 Manufacturer 填成了 Unknown。
        let module = MemoryModule {
            part: Some("UWA16GU03APA-56".to_string()),
            generation: Some("DDR5".to_string()),
            rated_mhz: Some(5600),
            size: Some(16 * 1024 * 1024 * 1024),
            ..Default::default()
        };
        assert_eq!(module.spec(), "紫光国芯 DDR5-5600");
        assert_eq!(module.label(), "紫光国芯 DDR5-5600 16.0 GB");

        // 厂商字段有值时优先用字段本身，不被料号覆盖。
        let known = MemoryModule {
            vendor: Some("Kingston".to_string()),
            part: Some("UWA16GU03APA-56".to_string()),
            ..Default::default()
        };
        assert_eq!(known.spec(), "金士顿");

        assert_eq!(part_vendor("M471A1K43DB1"), None);
        assert_eq!(part_vendor("CT16G56C46S5.M8G1"), Some("英睿达"));
    }

    /// 真实调用一次 WMI，验证 COM 调用与字段解析在本机可用。
    /// 会访问 WMI 服务，属于集成测试，默认忽略。
    #[cfg(windows)]
    #[test]
    #[ignore = "会访问 WMI，需要时执行 cargo test -- --ignored --nocapture"]
    fn collects_from_wmi() {
        let summary = collect().expect("应能采集到整机明细");
        println!(
            "机型={} · 系统={:?} · 版本={:?} · 内存={:?} · 显卡={:?} · 显示器={:?} · 电池={:?}",
            summary.machine(),
            summary.os_label(),
            summary.os_build_detail(),
            summary.memory.first().map(|module| module.label()),
            summary.primary_gpu().map(|gpu| gpu.name.clone()),
            summary.monitors.first().map(|monitor| monitor.label()),
            summary.battery.as_ref().and_then(|battery| battery.charge),
        );
        assert!(!summary.gpus.is_empty(), "应读到显卡列表");
        assert!(summary.os_label().is_some(), "应读到操作系统名称");
        assert!(!summary.disks.is_empty(), "应读到磁盘列表");
        assert!(summary.primary_disk.is_some(), "应定位到系统盘");
    }
}
