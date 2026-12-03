//! 整机明细：补齐 `sysinfo` 读不到的型号级信息。
//!
//! 处理器、内存容量、磁盘占用这些数据来自 `sysinfo`，但整机型号、内存条的
//! 厂商与频率、硬盘型号、独显显存、显示器面板与声卡等信息它并不提供。
//! 在 Windows 上这些数据藏在 WMI/CIM 里，本模块通过一次 PowerShell 调用批量
//! 取出，解析成 [`Summary`] 供页面使用。
//!
//! 之所以走 PowerShell 而不是引入 WMI 绑定库：一次调用即可覆盖十余个 WMI 类，
//! 不增加编译期依赖，也不会给二进制体积添负担。脚本以 UTF-16 编码传入，
//! 结果写入临时文件后再读取，避免控制台代码页带来的中文乱码。
//!
//! 其他平台没有这套数据源，[`spawn`] 返回 `None`，页面会退回 `sysinfo`
//! 与 DMI 的信息。

use std::collections::BTreeMap;
use std::sync::mpsc::{self, Receiver};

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
    pub fn spec(&self) -> String {
        let mut parts: Vec<String> = Vec::new();
        if let Some(vendor) = &self.vendor {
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
    /// 显存（字节）。`Win32_VideoController` 的 `AdapterRAM` 是 32 位字段，
    /// 显存大于 4 GB 会溢出，因此改从注册表读取 64 位值。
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
    /// 协商速率（bit/s）。
    pub speed_bps: Option<u64>,
    pub enabled: bool,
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
}

/// 一台机器的型号级明细。
#[derive(Default, Clone)]
pub struct Summary {
    pub system_vendor: Option<String>,
    pub system_model: Option<String>,
    pub system_type: Option<String>,
    /// SMBIOS 机箱类型码。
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
                // 厂商名有时已经包含在型号里，避免重复拼接。
                if model.to_uppercase().contains(&self.system_vendor.clone().unwrap_or_default().to_uppercase()) {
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
            Some(3 | 4 | 5 | 6 | 7 | 15 | 16) => "台式机",
            Some(8 | 9 | 10 | 14) => "笔记本电脑",
            Some(11) => "手持设备",
            Some(13) => "一体机",
            Some(17 | 23 | 28) => "服务器",
            Some(30 | 31 | 32) => "平板电脑",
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

    /// 完整版本号，例如 `26300.9711 (26H2)`。
    pub fn os_build_detail(&self) -> Option<String> {
        let build = self.os_build.as_ref()?;
        let mut text = match &self.os_ubr {
            Some(ubr) => format!("{build}.{ubr}"),
            None => build.clone(),
        };
        if let Some(display) = &self.os_display_version {
            text.push_str(&format!(" ({display})"));
        }
        Some(text)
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
            .filter(|s| !is_virtual_sound(&s.name))
            .collect();
        real.iter()
            .find(|s| s.name.to_uppercase().contains("REALTEK"))
            .or_else(|| real.first())
            .copied()
    }

    /// 优先展示的网卡：已启用且不是虚拟网卡。
    pub fn primary_net(&self) -> Option<&NetAdapter> {
        let real: Vec<&NetAdapter> = self
            .nets
            .iter()
            .filter(|n| !is_virtual_net(&n.name))
            .collect();
        real.iter()
            .find(|n| n.enabled)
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

/// 后台采集整机明细。Windows 上返回结果通道，其他平台返回 `None`。
///
/// 采集要启动一次 PowerShell（通常需要 1～2 秒），因此放在后台线程，
/// 界面先渲染，结果到了再刷新一帧。
pub fn spawn() -> Option<Receiver<Summary>> {
    if !cfg!(windows) {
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
    let file = std::env::temp_dir().join(format!("hw-info-{}.txt", std::process::id()));
    let path = file.to_string_lossy().to_string();
    let script = SCRIPT.replace("__OUT__", &path.replace('\'', "''"));

    let mut command = std::process::Command::new(powershell());
    command
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-ExecutionPolicy",
            "Bypass",
            "-EncodedCommand",
            &encode_utf16_base64(&script),
        ])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    {
        // CREATE_NO_WINDOW：GUI 进程调用控制台程序时不闪黑框。
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }

    let status = command.status().ok()?;
    let text = std::fs::read_to_string(&file).ok();
    let _ = std::fs::remove_file(&file);
    if !status.success() {
        return None;
    }
    parse(text?.trim_start_matches('\u{feff}'))
}

#[cfg(not(windows))]
fn collect() -> Option<Summary> {
    None
}

#[cfg(windows)]
fn powershell() -> std::path::PathBuf {
    // 优先用系统目录下的完整路径，PATH 被裁剪时也能启动。
    let system_root = std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".to_string());
    let full = std::path::Path::new(&system_root)
        .join("System32\\WindowsPowerShell\\v1.0\\powershell.exe");
    if full.exists() {
        full
    } else {
        std::path::PathBuf::from("powershell.exe")
    }
}

/// `-EncodedCommand` 要求 UTF-16LE 编码的 Base64 文本。
fn encode_utf16_base64(script: &str) -> String {
    const ALPHABET: &[u8; 64] =
        b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let bytes: Vec<u8> = script
        .encode_utf16()
        .flat_map(|unit| unit.to_le_bytes())
        .collect();
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = *chunk.get(1).unwrap_or(&0) as u32;
        let b2 = *chunk.get(2).unwrap_or(&0) as u32;
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(ALPHABET[(triple >> 18) as usize & 63] as char);
        out.push(ALPHABET[(triple >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 {
            ALPHABET[(triple >> 6) as usize & 63] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            ALPHABET[triple as usize & 63] as char
        } else {
            '='
        });
    }
    out
}

/// 把 `key|value` 行解析成结构体。
fn parse(text: &str) -> Option<Summary> {
    let mut map: BTreeMap<String, String> = BTreeMap::new();
    for line in text.lines() {
        let line = line.trim_end_matches('\r');
        if let Some((key, value)) = line.split_once('|') {
            let value = value.trim();
            if !value.is_empty() {
                map.insert(key.trim().to_string(), value.to_string());
            }
        }
    }
    if map.is_empty() {
        return None;
    }

    // 显存放在注册表里，按显卡名称与 WMI 的列表对齐。
    let vram: BTreeMap<String, u64> = indexed(&map, "vram.")
        .into_iter()
        .filter_map(|i| {
            let name = get(&map, &format!("vram.{i}.name"))?;
            let bytes = number::<u64>(&map, &format!("vram.{i}.bytes"))?;
            Some((name, bytes))
        })
        .collect();

    let gpus: Vec<GpuDevice> = indexed(&map, "gpu.")
        .into_iter()
        .filter_map(|i| {
            let name = get(&map, &format!("gpu.{i}.name"))?;
            Some(GpuDevice {
                vram: vram.get(&name).copied(),
                name,
                driver: get(&map, &format!("gpu.{i}.driver")),
                resolution: get(&map, &format!("gpu.{i}.res")),
                refresh_hz: number::<u32>(&map, &format!("gpu.{i}.hz")),
            })
        })
        .collect();

    let memory: Vec<MemoryModule> = indexed(&map, "mem.")
        .into_iter()
        .map(|i| {
            let part = get(&map, &format!("mem.{i}.part"));
            let reported = number::<u32>(&map, &format!("mem.{i}.speed"));
            MemoryModule {
                rated_mhz: rated_speed(part.as_deref(), reported),
                actual_mhz: number::<u32>(&map, &format!("mem.{i}.actual")),
                vendor: get(&map, &format!("mem.{i}.vendor")),
                part,
                generation: get(&map, &format!("mem.{i}.gen")),
                size: number::<u64>(&map, &format!("mem.{i}.size")),
                slot: get(&map, &format!("mem.{i}.slot")),
            }
        })
        .collect();

    let disks: Vec<DiskDevice> = indexed(&map, "dsk.")
        .into_iter()
        .map(|i| DiskDevice {
            model: get(&map, &format!("dsk.{i}.model")),
            bytes: number::<u64>(&map, &format!("dsk.{i}.bytes")),
            interface: get(&map, &format!("dsk.{i}.iface")),
        })
        .collect();

    let primary_disk = get(&map, "disk.model").map(|model| DiskDevice {
        bytes: number::<u64>(&map, "disk.bytes"),
        interface: get(&map, "disk.iface"),
        model: Some(model),
    });

    let monitors: Vec<Monitor> = indexed(&map, "mon.")
        .into_iter()
        .map(|i| Monitor {
            vendor: get(&map, &format!("mon.{i}.vendor")),
            id: get(&map, &format!("mon.{i}.id")),
            inch: number::<f32>(&map, &format!("mon.{i}.inch")),
        })
        .collect();

    let sounds: Vec<SoundDevice> = indexed(&map, "snd.")
        .into_iter()
        .filter_map(|i| {
            Some(SoundDevice {
                name: get(&map, &format!("snd.{i}.name"))?,
                vendor: get(&map, &format!("snd.{i}.vendor")),
            })
        })
        .collect();

    let nets: Vec<NetAdapter> = indexed(&map, "net.")
        .into_iter()
        .filter_map(|i| {
            Some(NetAdapter {
                name: get(&map, &format!("net.{i}.name"))?,
                mac: get(&map, &format!("net.{i}.mac")),
                connection: get(&map, &format!("net.{i}.conn")),
                speed_bps: number::<u64>(&map, &format!("net.{i}.speed")),
                enabled: get(&map, &format!("net.{i}.enabled"))
                    .map(|v| v.eq_ignore_ascii_case("true"))
                    .unwrap_or(false),
            })
        })
        .collect();

    let battery = get(&map, "bat.present").map(|_| Battery {
        charge: number::<u32>(&map, "bat.charge"),
        full_mwh: number::<u32>(&map, "bat.full"),
        design_mwh: number::<u32>(&map, "bat.design"),
        cycles: number::<u32>(&map, "bat.cycles"),
        on_ac: get(&map, "bat.ac")
            .map(|value| value.eq_ignore_ascii_case("true"))
            .unwrap_or(false),
    });

    Some(Summary {
        system_vendor: get(&map, "sys.vendor"),
        system_model: get(&map, "sys.model").or_else(|| get(&map, "sys.product")),
        system_type: get(&map, "sys.type"),
        chassis: number::<u32>(&map, "sys.chassis"),
        board_vendor: get(&map, "board.vendor"),
        board_name: get(&map, "board.name"),
        bios_vendor: get(&map, "bios.vendor"),
        bios_version: get(&map, "bios.version"),
        bios_date: get(&map, "bios.date"),
        os_caption: get(&map, "os.caption"),
        os_build: get(&map, "os.build"),
        os_ubr: get(&map, "os.ubr"),
        os_display_version: get(&map, "os.display_version"),
        os_arch: get(&map, "os.arch"),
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

fn get(map: &BTreeMap<String, String>, key: &str) -> Option<String> {
    map.get(key).cloned()
}

fn number<T: std::str::FromStr>(map: &BTreeMap<String, String>, key: &str) -> Option<T> {
    map.get(key)?.trim().parse().ok()
}

/// 取出某个前缀下的全部序号，例如 `mem.0.vendor` 得到 `0`。
fn indexed(map: &BTreeMap<String, String>, prefix: &str) -> Vec<usize> {
    let mut indices: Vec<usize> = map
        .keys()
        .filter_map(|key| key.strip_prefix(prefix)?.split('.').next()?.parse().ok())
        .collect();
    indices.sort_unstable();
    indices.dedup();
    indices
}

/// WMI 的 `Speed` 只反映内存当前的时钟，主板降频时会低于标称值。
/// 英睿达 / 美光的 `CT` 系列型号把标称频率编码在型号里
/// （`CT16G56C46S5` 中的 `56` 即 5600），据此还原标称值。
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

/// 常见厂商的中文名，未知时原样返回。
pub fn vendor_cn(vendor: &str) -> String {
    let key = vendor.trim().to_ascii_uppercase();
    let name = match key.as_str() {
        "COLORFUL" | "COLORFUL TECHNOLOGY" => "七彩虹",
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
    ["VIRTUAL", "虚拟", "FXSOUND", "STEAM STREAMING", "BLUETOOTH", "蓝牙"]
        .iter()
        .any(|keyword| upper.contains(keyword))
}

fn is_virtual_net(name: &str) -> bool {
    let upper = name.to_ascii_uppercase();
    ["TAP-WINDOWS", "VIRTUAL", "BLUETOOTH", "蓝牙", "LOOPBACK", "VPN"]
        .iter()
        .any(|keyword| upper.contains(keyword))
}

/// 采集脚本。`__OUT__` 会被替换成临时文件路径，结果按 `key|value` 逐行写出。
const SCRIPT: &str = r#"
$ErrorActionPreference = 'SilentlyContinue'
$out = '__OUT__'

$lines = New-Object System.Collections.Generic.List[string]
$placeholders = @('', 'None', 'Not Applicable', 'Not Specified', 'Unknown', 'To Be Filled By O.E.M.', 'Default string', 'System Product Name', 'System Version', 'OEM', 'O.E.M.')
function Add-Line([string]$k, $v) {
    if ($null -eq $v) { return }
    $s = ([string]$v).Trim()
    if ($placeholders -contains $s) { return }
    $lines.Add("$k|$s")
}

$cs   = Get-CimInstance Win32_ComputerSystem
$csp  = Get-CimInstance Win32_ComputerSystemProduct
$bb   = Get-CimInstance Win32_BaseBoard
$bios = Get-CimInstance Win32_BIOS
$os   = Get-CimInstance Win32_OperatingSystem
$enc  = Get-CimInstance Win32_SystemEnclosure

Add-Line 'sys.vendor'    $cs.Manufacturer
Add-Line 'sys.model'     $cs.Model
Add-Line 'sys.product'   $csp.Name
Add-Line 'sys.type'      $cs.SystemType
Add-Line 'sys.chassis'   ($enc.ChassisTypes | Select-Object -First 1)
Add-Line 'board.vendor'  $bb.Manufacturer
Add-Line 'board.name'    $bb.Product
Add-Line 'bios.vendor'   $bios.Manufacturer
Add-Line 'bios.version'  $bios.SMBIOSBIOSVersion
if ($bios.ReleaseDate) { Add-Line 'bios.date' $bios.ReleaseDate.ToString('yyyy-MM-dd') }
Add-Line 'os.caption'    $os.Caption
Add-Line 'os.version'    $os.Version
Add-Line 'os.build'      $os.BuildNumber
Add-Line 'os.arch'       $os.OSArchitecture
$ver = Get-ItemProperty 'HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion'
Add-Line 'os.display_version' $ver.DisplayVersion
Add-Line 'os.ubr'        $ver.UBR

$typeMap = @{ 20 = 'DDR'; 21 = 'DDR2'; 22 = 'DDR2'; 24 = 'DDR3'; 26 = 'DDR4'; 27 = 'LPDDR'; 28 = 'LPDDR2'; 29 = 'LPDDR3'; 30 = 'LPDDR4'; 34 = 'DDR5'; 35 = 'LPDDR5' }
$i = 0
foreach ($m in Get-CimInstance Win32_PhysicalMemory) {
    Add-Line "mem.$i.vendor" $m.Manufacturer
    Add-Line "mem.$i.part"   $m.PartNumber
    Add-Line "mem.$i.gen"    $typeMap[[int]$m.SMBIOSMemoryType]
    Add-Line "mem.$i.speed"  $m.Speed
    Add-Line "mem.$i.actual" $m.ConfiguredClockSpeed
    Add-Line "mem.$i.size"   $m.Capacity
    Add-Line "mem.$i.slot"   $m.DeviceLocator
    $i++
}

$sysLetter = ($env:SystemDrive -replace ':', '')
# 分区名里带物理磁盘序号（Disk #0, Partition #1），据此定位系统盘。
$primaryIndex = $null
foreach ($link in (Get-CimInstance Win32_LogicalDiskToPartition)) {
    if ($link.Dependent.DeviceID -eq "${sysLetter}:") {
        if ($link.Antecedent.DeviceID -match '^Disk #(\d+)') { $primaryIndex = [int]$Matches[1] }
    }
}
$disks = @(Get-CimInstance Win32_DiskDrive)
$primary = $disks | Where-Object { $_.Index -eq $primaryIndex } | Select-Object -First 1
if (-not $primary) { $primary = $disks | Sort-Object Size -Descending | Select-Object -First 1 }
if ($primary) {
    Add-Line 'disk.model'  $primary.Model
    Add-Line 'disk.bytes'  $primary.Size
    Add-Line 'disk.iface'  $primary.InterfaceType
}
$i = 0
foreach ($d in $disks) {
    Add-Line "dsk.$i.model" $d.Model
    Add-Line "dsk.$i.bytes" $d.Size
    Add-Line "dsk.$i.iface" $d.InterfaceType
    $i++
}

$i = 0
foreach ($g in (Get-CimInstance Win32_VideoController)) {
    Add-Line "gpu.$i.name"   $g.Name
    Add-Line "gpu.$i.driver" $g.DriverVersion
    if ($g.CurrentHorizontalResolution -and $g.CurrentVerticalResolution) {
        Add-Line "gpu.$i.res" ("{0}x{1}" -f $g.CurrentHorizontalResolution, $g.CurrentVerticalResolution)
    }
    if ($g.CurrentRefreshRate) { Add-Line "gpu.$i.hz" $g.CurrentRefreshRate }
    $i++
}

$classKey = 'HKLM:\SYSTEM\CurrentControlSet\Control\Class\{4d36e968-e325-11ce-bfc1-08002be10318}'
$i = 0
foreach ($k in (Get-ChildItem $classKey)) {
    if ($k.PSChildName -match '^\d{4}$') {
        $p = Get-ItemProperty $k.PSPath
        if ($p.DriverDesc -and $p.'HardwareInformation.qwMemorySize') {
            Add-Line "vram.$i.name"  $p.DriverDesc
            Add-Line "vram.$i.bytes" ([int64]$p.'HardwareInformation.qwMemorySize')
            $i++
        }
    }
}

$i = 0
foreach ($m in (Get-CimInstance -Namespace root\wmi -ClassName WmiMonitorID)) {
    $vendor = -join ($m.ManufacturerName | Where-Object { $_ -ne 0 } | ForEach-Object { [char]$_ })
    $name   = -join ($m.UserFriendlyName | Where-Object { $_ -ne 0 } | ForEach-Object { [char]$_ })
    $id     = (($m.InstanceName -split '\\')[1]) -replace '_\d+$', ''
    Add-Line "mon.$i.vendor" $vendor
    Add-Line "mon.$i.name"   $name
    Add-Line "mon.$i.id"     $id
    $i++
}
$i = 0
foreach ($d in (Get-CimInstance -Namespace root\wmi -ClassName WmiMonitorBasicDisplayParams)) {
    $w = [double]$d.MaxHorizontalImageSize
    $h = [double]$d.MaxVerticalImageSize
    if ($w -gt 0 -and $h -gt 0) {
        Add-Line "mon.$i.inch" ([math]::Round([math]::Sqrt($w * $w + $h * $h) / 2.54, 1))
    }
    $i++
}

$i = 0
foreach ($s in (Get-CimInstance Win32_SoundDevice)) {
    Add-Line "snd.$i.name"   $s.Name
    Add-Line "snd.$i.vendor" $s.Manufacturer
    $i++
}

$i = 0
foreach ($n in (Get-CimInstance Win32_NetworkAdapter -Filter 'PhysicalAdapter=True')) {
    Add-Line "net.$i.name"    $n.Name
    Add-Line "net.$i.mac"     $n.MACAddress
    Add-Line "net.$i.conn"    $n.NetConnectionID
    Add-Line "net.$i.speed"   $n.Speed
    Add-Line "net.$i.enabled" $n.NetEnabled
    $i++
}

$bat = Get-CimInstance Win32_Battery | Select-Object -First 1
if ($bat) {
    Add-Line 'bat.present' 'true'
    Add-Line 'bat.charge'  $bat.EstimatedChargeRemaining
    Add-Line 'bat.full'    $bat.FullChargeCapacity
    Add-Line 'bat.design'  $bat.DesignCapacity
    if ($bat.BatteryStatus -eq 2) { Add-Line 'bat.ac' 'true' } else { Add-Line 'bat.ac' 'false' }
    foreach ($b in (Get-CimInstance -Namespace root\wmi -ClassName BatteryFullChargedCapacity)) {
        if ($b.FullChargedCapacity -gt 0) { Add-Line 'bat.full' $b.FullChargedCapacity }
    }
    foreach ($b in (Get-CimInstance -Namespace root\wmi -ClassName BatteryStaticData)) {
        if ($b.DesignedCapacity -gt 0) { Add-Line 'bat.design' $b.DesignedCapacity }
    }
    foreach ($b in (Get-CimInstance -Namespace root\wmi -ClassName BatteryCycleCount)) {
        if ($b.CycleCount -gt 0) { Add-Line 'bat.cycles' $b.CycleCount }
    }
}

$lines | Out-File -FilePath $out -Encoding utf8
"#;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_key_value_lines() {
        let text = "sys.vendor|COLORFUL\nsys.model|P16 23\ncpu.cores|10\nmem.0.size|17179869184\nmem.0.part|CT16G56C46S5.M8G1\n";
        let summary = parse(text).expect("应能解析");
        assert_eq!(summary.system_vendor.as_deref(), Some("COLORFUL"));
        assert_eq!(summary.memory.len(), 1);
        assert_eq!(summary.memory[0].size, Some(17_179_869_184));
    }

    #[test]
    fn infers_rated_speed_from_crucial_part_number() {
        assert_eq!(rated_speed(Some("CT16G56C46S5.M8G1"), Some(5200)), Some(5600));
        assert_eq!(rated_speed(Some("M471A1K43DB1"), Some(3200)), Some(3200));
        assert_eq!(rated_speed(None, Some(4800)), Some(4800));
    }

    #[test]
    fn picks_discrete_gpu_and_localizes_vendor() {
        let text = "gpu.0.name|GameViewer Virtual Display Adapter\ngpu.1.name|Intel(R) UHD Graphics\ngpu.2.name|NVIDIA GeForce RTX 4060 Laptop GPU\nsys.vendor|COLORFUL\nsys.model|P16 23\nsys.chassis|10\n";
        let summary = parse(text).expect("应能解析");
        let gpu = summary.primary_gpu().expect("应有主显卡");
        assert!(gpu.name.contains("RTX 4060"));
        assert_eq!(summary.machine(), "七彩虹 P16 23");
        assert_eq!(summary.chassis_label(), "笔记本电脑");
    }

    #[test]
    fn localizes_os_caption() {
        let text = "os.caption|Microsoft Windows 11 Pro\nos.arch|64 位\n";
        let summary = parse(text).expect("应能解析");
        assert_eq!(summary.os_label().as_deref(), Some("Windows 11 专业版 64 位"));
    }

    #[test]
    fn encodes_utf16_base64() {
        // "a" 的 UTF-16LE 是 61 00，Base64 为 YQA=。
        assert_eq!(encode_utf16_base64("a"), "YQA=");
        assert_eq!(encode_utf16_base64("ab"), "YQBiAA==");
    }

    /// 真实调用一次 WMI，验证脚本、编码与解析在本机可用。
    /// 会启动 PowerShell，属于集成测试，默认忽略。
    #[cfg(windows)]
    #[test]
    #[ignore = "会启动 PowerShell，需要时执行 cargo test -- --ignored --nocapture"]
    fn collects_from_wmi() {
        let summary = collect().expect("应能采集到整机明细");
        println!(
            "机型={} · 系统={:?} · 版本={:?} · 内存={:?} · 显卡={:?}",
            summary.machine(),
            summary.os_label(),
            summary.os_build_detail(),
            summary.memory.first().map(|module| module.label()),
            summary.primary_gpu().map(|gpu| gpu.name.clone()),
        );
        assert!(!summary.gpus.is_empty(), "应读到显卡列表");
        assert!(summary.os_label().is_some(), "应读到操作系统名称");
        assert!(!summary.disks.is_empty(), "应读到磁盘列表");
    }
}
