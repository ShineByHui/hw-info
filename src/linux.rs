//! Linux 平台采集：用 sysfs / procfs 补齐 `sysinfo` 读不到的型号级信息。
//!
//! 只读内核暴露的标准接口（`/sys/block`、`/sys/class/drm`、
//! `/sys/class/power_supply`、`/proc/asound`、`/etc/os-release`），不调用
//! `dmidecode`、`lspci` 这类由发行版自行决定装不装、装哪个版本的工具，也不
//! 依赖某个桌面环境，因此换发行版、进容器、进虚拟机都不会整块失效。
//!
//! 读不到的项一律留空，由页面回退到 `sysinfo` 与 DMI，而不是猜一个值。
//! 典型例子是内存条：SMBIOS 表 `/sys/firmware/dmi/tables/DMI` 只有 root 能读，
//! 非 root 运行时就拿不到。这种「需要提权」的项不静默丢弃，而是走
//! [`needs_permission`] + [`request_smbios`]：由界面上的按钮触发 polkit 授权框，
//! 以 root 只读一次表，结果缓存到用户目录，下次启动不再弹窗。

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use crate::summary::{
    Battery, DiskDevice, GpuDevice, MemoryModule, Monitor, NetAdapter, SoundDevice, Summary,
};

/// 采集整机明细。任何一项失败都只是留空，不会整体返回 `None`。
pub fn collect() -> Option<Summary> {
    let dmi = crate::dmi::read();
    let (disks, primary_disk) = block_disks();
    let (gpus, monitors) = graphics();

    Some(Summary {
        system_vendor: dmi.as_ref().and_then(|dmi| dmi.system_vendor.clone()),
        system_model: dmi.as_ref().and_then(|dmi| dmi.product_name.clone()),
        system_type: dmi.as_ref().and_then(|dmi| dmi.product_version.clone()),
        chassis: chassis_type().and_then(pc_system_type),
        board_vendor: dmi.as_ref().and_then(|dmi| dmi.board_vendor.clone()),
        board_name: dmi.as_ref().and_then(|dmi| dmi.board_name.clone()),
        bios_vendor: dmi.as_ref().and_then(|dmi| dmi.bios_vendor.clone()),
        bios_version: dmi.as_ref().and_then(|dmi| dmi.bios_version.clone()),
        bios_date: dmi.as_ref().and_then(|dmi| dmi.bios_date.clone()),
        os_caption: os_caption(),
        os_kernel: read_trimmed("/proc/sys/kernel/osrelease"),
        os_arch: Some(arch_label()),
        memory: smbios_memory(),
        primary_disk,
        disks,
        gpus,
        monitors,
        sounds: sound_cards(),
        nets: net_adapters(),
        battery: battery(),
        ..Default::default()
    })
}

// ---------------------------------------------------------------- 系统版本

/// `/etc/os-release` 里的 `PRETTY_NAME`，例如 `Ubuntu 26.04 LTS`。
///
/// 这是各发行版约定的文件，systemd 系、Debian 系、Arch、openSUSE 都有；
/// 老系统缺 `/etc/os-release` 时读 `/usr/lib/os-release`。
fn os_caption() -> Option<String> {
    for path in ["/etc/os-release", "/usr/lib/os-release"] {
        let Ok(text) = std::fs::read_to_string(path) else {
            continue;
        };
        let fields = parse_os_release(&text);
        let caption = fields.get("PRETTY_NAME").cloned().or_else(|| {
            let name = fields.get("NAME")?;
            Some(match fields.get("VERSION") {
                Some(version) => format!("{name} {version}"),
                None => name.clone(),
            })
        });
        if caption.is_some() {
            return caption;
        }
    }
    None
}

fn parse_os_release(text: &str) -> HashMap<String, String> {
    let mut fields = HashMap::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let value = value
            .trim()
            .trim_matches('"')
            .replace("\\\"", "\"")
            .replace("\\'", "'");
        if !value.is_empty() {
            fields.insert(key.trim().to_string(), value);
        }
    }
    fields
}

/// 与 Windows 的「64 位」保持一致的说法，而不是直接写 `x86_64`。
fn arch_label() -> String {
    match std::env::consts::ARCH {
        "x86" | "arm" | "x86_32" => "32 位",
        _ => "64 位",
    }
    .to_string()
}

// ---------------------------------------------------------------- 机箱与固件

/// SMBIOS 的机箱类型码，见 `/sys/class/dmi/id/chassis_type`。
fn chassis_type() -> Option<u32> {
    read_trimmed("/sys/class/dmi/id/chassis_type")?.parse().ok()
}

/// 把 SMBIOS 的机箱类型码换算成 WMI `PCSystemType` 的口径，
/// 这样 Windows 与 Linux 共用 `Summary::chassis_label()` 一套文案。
fn pc_system_type(chassis: u32) -> Option<u32> {
    Some(match chassis {
        // 便携类：Portable、Laptop、Notebook、Hand Held、Docking、Sub Notebook、
        // Tablet、Convertible、Detachable、Stick PC
        8 | 9 | 10 | 11 | 12 | 14 | 30 | 31 | 32 | 36 => 2,
        // 服务器：Main Server、Rack Mount、Blade、Blade Enclosure
        17 | 23 | 28 | 29 => 4,
        // 台式与一体机、迷你主机等
        1..=7 | 13 | 15 | 16 | 33 | 34 | 35 => 1,
        _ => return None,
    })
}

// ---------------------------------------------------------------- 内存条

/// SMBIOS 结构表：内核把它的权限固定为 `0400 root`，只有 root 读得到。
const SMBIOS_TABLE: &str = "/sys/firmware/dmi/tables/DMI";

/// 从 SMBIOS 结构表里读内存条。
///
/// 表本身属于 root（`-r--------`），普通用户拿到空列表，界面据此提示授权。
fn smbios_memory() -> Vec<MemoryModule> {
    let Some(data) = smbios_table() else {
        return Vec::new();
    };
    parse_smbios_memory(&data)
}

/// 读 SMBIOS 表：先直读 sysfs（root 运行时就是这条路），再读上次授权留下的缓存。
pub fn smbios_table() -> Option<Vec<u8>> {
    read_table_direct().or_else(|| {
        let data = std::fs::read(cache_path()?).ok()?;
        (!data.is_empty()).then_some(data)
    })
}

/// 直接读 sysfs；非 root 会拿到 `Permission denied`。
fn read_table_direct() -> Option<Vec<u8>> {
    let data = std::fs::read(SMBIOS_TABLE).ok()?;
    (!data.is_empty()).then_some(data)
}

/// 是否还在等用户授权：直读失败且没有缓存时返回 `true`。
pub fn needs_permission() -> bool {
    smbios_table().is_none()
}

/// 通过 polkit 申请一次授权，以 root 身份只读一次 SMBIOS 表。
///
/// 做法是重新执行自己（`--dump-dmi`）而不是把整份权限交给主进程：子进程除了把表
/// 写到 stdout 什么也不做，用完即退；主进程始终以普通用户身份运行。密码框由桌面
/// 自带的 polkit 认证代理弹出，非交互环境（无 session bus）会直接失败并返回原因。
pub fn request_smbios() -> Result<Vec<u8>, String> {
    // 本身就有权限（以 root 运行、或调试时放宽了权限）就不用再向自己授权。
    if let Some(table) = read_table_direct() {
        return Ok(table);
    }
    let exe = std::env::current_exe().map_err(|error| format!("找不到自身路径：{error}"))?;
    if !command_exists("pkexec") {
        return Err(manual_command_hint(&exe));
    }

    let output = std::process::Command::new("pkexec")
        .arg(&exe)
        .arg("--dump-dmi")
        // 子进程只需要读表，不需要显示环境；清干净免得被当成 GUI 程序。
        .env_remove("DISPLAY")
        .env_remove("WAYLAND_DISPLAY")
        .output()
        .map_err(|error| format!("无法启动授权进程：{error}"))?;

    if !output.status.success() {
        let reason = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(match output.status.code() {
            // pkexec: 126 = 用户取消 / 认证代理不可用，127 = 未获授权。
            Some(126) => "已取消授权，内存条明细仍不可用".to_string(),
            Some(127) => "授权未通过".to_string(),
            _ if !reason.is_empty() => reason,
            _ => "授权失败".to_string(),
        });
    }
    if output.stdout.is_empty() {
        return Err("授权成功但没读到 SMBIOS 表（固件可能没提供）".to_string());
    }

    // 缓存下来，下次启动直接读，不再弹窗；表里有主板序列号，只给自己读。
    if let Some(path) = cache_path() {
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Ok(mut file) = std::fs::File::create(&path) {
            use std::io::Write;
            use std::os::unix::fs::PermissionsExt;
            let _ = file.write_all(&output.stdout);
            let _ = file.set_permissions(std::fs::Permissions::from_mode(0o600));
        }
    }
    Ok(output.stdout)
}

/// 授权结果的缓存位置：`$XDG_CACHE_HOME/hw-info/smbios-dmi.bin`。
fn cache_path() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".cache")))?;
    Some(base.join("hw-info").join("smbios-dmi.bin"))
}

/// 没有 polkit 时的退路：让用户自己跑一次，把表写进缓存。
fn manual_command_hint(exe: &Path) -> String {
    match cache_path() {
        Some(path) => format!(
            "未找到 pkexec，可执行一次：sudo {} --dump-dmi > {}",
            exe.display(),
            path.display()
        ),
        None => format!(
            "未找到 pkexec，可执行一次：sudo {} --dump-dmi",
            exe.display()
        ),
    }
}

/// `PATH` 里是否有这个命令；只用 `Command::new` 会在报错时才暴露缺失。
fn command_exists(name: &str) -> bool {
    std::env::var_os("PATH")
        .map(|paths| std::env::split_paths(&paths).any(|dir| dir.join(name).is_file()))
        .unwrap_or(false)
}

/// 遍历 SMBIOS 结构，取类型 17（Memory Device）。
fn parse_smbios_memory(data: &[u8]) -> Vec<MemoryModule> {
    let mut modules = Vec::new();
    let mut offset = 0usize;
    while offset + 4 <= data.len() {
        let kind = data[offset];
        let length = usize::from(data[offset + 1]);
        if length < 4 {
            break;
        }
        let formatted_end = offset + length;
        if formatted_end > data.len() {
            break;
        }
        // 字段偏移按规范是从结构开头算的（含 4 字节头），所以这里连头一起传。
        let structure = &data[offset..formatted_end];
        let (strings, next) = smbios_strings(data, formatted_end);
        if kind == 0x11 {
            if let Some(module) = memory_module(structure, &strings) {
                modules.push(module);
            }
        }
        if kind == 0x7f || next <= offset {
            break;
        }
        offset = next;
    }
    modules
}

/// 读取结构后面的字符串区，返回 (字符串列表, 下一个结构的起点)。
fn smbios_strings(data: &[u8], start: usize) -> (Vec<String>, usize) {
    let mut strings = Vec::new();
    let mut cursor = start;
    while cursor < data.len() {
        let Some(length) = data[cursor..].iter().position(|byte| *byte == 0) else {
            return (strings, data.len());
        };
        if length == 0 {
            // 字符串区以两个连续的 0 结束。没有字符串的结构（如类型 15 系统事件日志）
            // 这两个 0 紧挨在结构末尾，要一起吃进；有字符串时前面的 0 已经随字符串
            // 一起跳过，这里只剩最后那一个。
            let next = if strings.is_empty() && data.get(cursor + 1) == Some(&0) {
                cursor + 2
            } else {
                cursor + 1
            };
            return (strings, next);
        }
        let text = String::from_utf8_lossy(&data[cursor..cursor + length]);
        strings.push(text.trim().to_string());
        cursor += length + 1;
    }
    (strings, data.len())
}

fn memory_module(structure: &[u8], strings: &[String]) -> Option<MemoryModule> {
    let size = memory_size(structure)?;
    if size == 0 {
        return None;
    }
    // 空插槽也会有一条记录，容量为 0 时上面已经跳过。
    Some(MemoryModule {
        vendor: smbios_string(structure, strings, 0x17),
        part: smbios_string(structure, strings, 0x1a),
        generation: structure
            .get(0x12)
            .and_then(|code| crate::summary::memory_generation(u32::from(*code)))
            .map(str::to_string),
        rated_mhz: speed_mhz(structure, 0x15),
        actual_mhz: speed_mhz(structure, 0x20),
        size: Some(size),
        slot: smbios_string(structure, strings, 0x10),
    })
}

/// 速度字段（MHz）：`0` 与 `0xFFFF` 都表示未知，不能当成频率显示。
fn speed_mhz(structure: &[u8], offset: usize) -> Option<u32> {
    u16_at(structure, offset)
        .filter(|mhz| *mhz >= 100 && *mhz != u16::MAX)
        .map(u32::from)
}

/// 单条容量（字节）。SMBIOS 用 MB 记录，`0x7FFF` 表示改看扩展字段（仍是 MB），
/// `0xFFFF` 表示未知；最高位为 1 时单位是 KB。
fn memory_size(structure: &[u8]) -> Option<u64> {
    let raw = u16_at(structure, 0x0c)?;
    match raw {
        0 | 0xffff => None,
        0x7fff => u32_at(structure, 0x1c).map(|mb| u64::from(mb) * 1024 * 1024),
        _ if raw & 0x8000 != 0 => Some(u64::from(raw & 0x7fff) * 1024),
        _ => Some(u64::from(raw) * 1024 * 1024),
    }
}

/// 按 SMBIOS 的 1 起始编号取字符串。
fn smbios_string(structure: &[u8], strings: &[String], offset: usize) -> Option<String> {
    let index = usize::from(*structure.get(offset)?);
    if index == 0 {
        return None;
    }
    crate::summary::value(strings.get(index - 1).cloned())
}

fn u16_at(data: &[u8], offset: usize) -> Option<u16> {
    Some(u16::from_le_bytes([
        *data.get(offset)?,
        *data.get(offset + 1)?,
    ]))
}

fn u32_at(data: &[u8], offset: usize) -> Option<u32> {
    Some(u32::from_le_bytes([
        *data.get(offset)?,
        *data.get(offset + 1)?,
        *data.get(offset + 2)?,
        *data.get(offset + 3)?,
    ]))
}

// ---------------------------------------------------------------- 磁盘

/// 这些是内核的虚拟块设备，不是用户理解的「硬盘」。
const VIRTUAL_BLOCK: [&str; 7] = ["loop", "ram", "zram", "dm-", "md", "sr", "nbd"];

fn block_disks() -> (Vec<DiskDevice>, Option<DiskDevice>) {
    let Ok(entries) = std::fs::read_dir("/sys/block") else {
        return (Vec::new(), None);
    };
    let mut physical: Vec<(String, DiskDevice)> = entries
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().to_string();
            if VIRTUAL_BLOCK.iter().any(|prefix| name.starts_with(prefix)) {
                return None;
            }
            let base = entry.path();
            // /sys/block/<dev>/size 的单位固定是 512 字节扇区。
            let bytes = read_number(base.join("size"))?.checked_mul(512)?;
            // 容量为 0 的是没有介质的读卡器之类，不当作磁盘。
            if bytes == 0 {
                return None;
            }
            let model = read_trimmed(base.join("device/model"))
                .or_else(|| read_trimmed(base.join("device/name")))
                .map(|model| crate::summary::clean(&model));
            let interface = if name.starts_with("nvme") {
                Some("NVMe".to_string())
            } else if is_usb(&base) {
                Some("USB".to_string())
            } else {
                None
            };
            Some((
                name,
                DiskDevice {
                    model,
                    bytes: Some(bytes),
                    interface,
                    kind: disk_kind(&base),
                },
            ))
        })
        .collect();

    // 容量大的排前面，页面默认展示主硬盘。
    physical.sort_by(|a, b| b.1.bytes.unwrap_or(0).cmp(&a.1.bytes.unwrap_or(0)));

    let primary = root_device().and_then(|root| {
        // 分区名（nvme1n1p2 / sda2）取最长匹配的整盘名。
        physical
            .iter()
            .filter(|(name, _)| is_partition_of(&root, name))
            .max_by_key(|(name, _)| name.len())
            .map(|(_, disk)| disk.clone())
    });

    (
        physical.into_iter().map(|(_, disk)| disk).collect(),
        primary,
    )
}

/// 根文件系统所在的设备名，例如 `nvme1n1p2`。
fn root_device() -> Option<String> {
    let mounts = std::fs::read_to_string("/proc/mounts").ok()?;
    mounts.lines().find_map(|line| {
        let mut fields = line.split_whitespace();
        let source = fields.next()?;
        let target = fields.next()?;
        (target == "/").then(|| source.strip_prefix("/dev/").unwrap_or(source).to_string())
    })
}

fn is_partition_of(root: &str, disk: &str) -> bool {
    root.strip_prefix(disk).is_some_and(|rest| {
        rest.is_empty()
            || rest
                .strip_prefix('p')
                .is_some_and(|tail| !tail.is_empty() && tail.chars().all(|c| c.is_ascii_digit()))
            || rest.chars().all(|c| c.is_ascii_digit())
    })
}

/// `queue/rotational` 是 0/1，各发行版一致；NVMe 与绝大多数 SSD 都是 0。
fn disk_kind(base: &Path) -> Option<String> {
    Some(
        match read_trimmed(base.join("queue/rotational"))?.as_str() {
            "0" => "固态硬盘",
            "1" => "机械硬盘",
            _ => return None,
        }
        .to_string(),
    )
}

fn is_usb(base: &Path) -> bool {
    std::fs::canonicalize(base)
        .map(|path| path.to_string_lossy().contains("/usb"))
        .unwrap_or(false)
}

// ---------------------------------------------------------------- 显卡与显示器

fn graphics() -> (Vec<GpuDevice>, Vec<Monitor>) {
    let Ok(entries) = std::fs::read_dir("/sys/class/drm") else {
        return (Vec::new(), Vec::new());
    };
    let mut cards: Vec<String> = entries
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().to_string())
        .filter(|name| {
            name.strip_prefix("card")
                .is_some_and(|index| !index.is_empty() && index.chars().all(|c| c.is_ascii_digit()))
        })
        .collect();
    cards.sort();

    let mut gpus: Vec<GpuDevice> = Vec::new();
    let mut monitors: Vec<Monitor> = Vec::new();
    for card in &cards {
        let base = PathBuf::from("/sys/class/drm").join(card);
        let uevent = std::fs::read_to_string(base.join("device/uevent")).unwrap_or_default();
        let driver = uevent_field(&uevent, "DRIVER");
        let pci_id = uevent_field(&uevent, "PCI_ID");
        let slot = uevent_field(&uevent, "PCI_SLOT_NAME");
        let name = gpu_name(driver.as_deref(), pci_id.as_deref(), slot.as_deref())
            .unwrap_or_else(|| "未知显卡".to_string());

        let mut resolution: Option<String> = None;
        for connector in connectors(card) {
            if read_trimmed(connector.join("status")).as_deref() != Some("connected") {
                continue;
            }
            let mode = read_trimmed(connector.join("modes"))
                .and_then(|modes| modes.lines().next().map(str::to_string))
                .filter(|mode| mode.contains('x'));
            let edid = std::fs::read(connector.join("edid"))
                .ok()
                .unwrap_or_default();
            let parsed = parse_edid(&edid);
            // 同一张卡上可能有多个显示器，主分辨率取第一个已连接的。
            if resolution.is_none() {
                resolution.clone_from(&mode);
            }
            if let Some(edid) = parsed {
                monitors.push(Monitor {
                    vendor: Some(edid.vendor),
                    id: Some(edid.id),
                    inch: edid.inch,
                });
            }
        }

        let mut vram =
            read_number(base.join("device/mem_info_vram_total")).filter(|bytes| *bytes > 0);
        if vram.is_none() {
            if let (Some("nvidia"), Some(slot)) = (driver.as_deref(), slot.as_deref()) {
                vram = nvidia_vram(slot);
            }
        }

        gpus.push(GpuDevice {
            name,
            driver: driver.clone(),
            resolution,
            // sysfs 只给出模式列表，没有当前刷新率；宁可不显示也不猜。
            refresh_hz: None,
            vram,
        });
    }
    (gpus, monitors)
}

struct Edid {
    /// PnP 厂商码，例如 `BOE`。
    vendor: String,
    /// 厂商码加产品号，与 WMI 的实例名同构，例如 `BOE0A1F`。
    id: String,
    inch: Option<f32>,
}

/// 解析 128 字节的基础 EDID 块：厂商码、产品号、物理尺寸与首个详细时序的刷新率。
fn parse_edid(bytes: &[u8]) -> Option<Edid> {
    const HEADER: [u8; 8] = [0x00, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x00];
    if bytes.len() < 128 || bytes[..8] != HEADER {
        return None;
    }
    let vendor = pnp_id(u16::from_be_bytes([bytes[8], bytes[9]]));
    let product = u16::from_le_bytes([bytes[10], bytes[11]]);
    let width = u32::from(bytes[21]);
    let height = u32::from(bytes[22]);
    Some(Edid {
        id: format!("{vendor}{product:04X}"),
        vendor,
        inch: crate::summary::monitor_inch(Some(width), Some(height)),
    })
}

/// EDID 用 5 位表示字母（1 对应 A），拼出三字母的 PnP 厂商码。
fn pnp_id(raw: u16) -> String {
    (0..3)
        .map(|index| {
            let value = ((raw >> (10 - index * 5)) & 0x1f) as u8;
            (b'A' + value.saturating_sub(1)) as char
        })
        .collect()
}

/// 显卡名称：先问 NVIDIA 驱动，再查 `pci.ids`，最后退回驱动名。
fn gpu_name(driver: Option<&str>, pci_id: Option<&str>, slot: Option<&str>) -> Option<String> {
    if let Some(model) = nvidia_model(slot) {
        return Some(model);
    }
    if let Some(name) = pci_id.and_then(pci_lookup) {
        return Some(name);
    }
    driver.map(driver_label)
}

/// NVIDIA 专有驱动会把营销名写在 `/proc/driver/nvidia/gpus/<PCI 地址>/information`。
fn nvidia_model(slot: Option<&str>) -> Option<String> {
    let slot = slot?;
    let text =
        std::fs::read_to_string(format!("/proc/driver/nvidia/gpus/{slot}/information")).ok()?;
    text.lines().find_map(|line| {
        let (key, value) = line.split_once(':')?;
        (key.trim() == "Model" && !value.trim().is_empty()).then(|| value.trim().to_string())
    })
}

/// NVIDIA 专有驱动不在 sysfs 暴露显存，改问 `nvidia-smi`（随驱动一起安装）。
fn nvidia_vram(slot: &str) -> Option<u64> {
    let output = std::process::Command::new("nvidia-smi")
        .args([
            "--query-gpu=pci.bus_id,memory.total",
            "--format=csv,noheader,nounits",
        ])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&output.stdout);
    text.lines().find_map(|line| {
        let (bus, mib) = line.split_once(',')?;
        if !same_pci_address(bus.trim(), slot) {
            return None;
        }
        Some(mib.trim().parse::<u64>().ok()? * 1024 * 1024)
    })
}

/// `00000000:01:00.0` 与 `0000:01:00.0` 视为同一个 PCI 地址。
fn same_pci_address(left: &str, right: &str) -> bool {
    let normalize = |address: &str| -> Vec<String> {
        address
            .split(':')
            .map(|part| part.trim_start_matches('0').to_ascii_lowercase())
            .collect()
    };
    let (left, right) = (normalize(left), normalize(right));
    left.len() == right.len() && left.iter().zip(&right).all(|(a, b)| a == b)
}

/// 查 `pci.ids` 得到 `厂商 设备` 的名称；文件来自 hwdata 包，缺失时返回 `None`。
fn pci_lookup(id: &str) -> Option<String> {
    let (vendor, device) = id.split_once(':')?;
    let (vendor, device) = (vendor.trim(), device.trim());
    let data = [
        "/usr/share/hwdata/pci.ids",
        "/usr/share/misc/pci.ids",
        "/usr/share/pci.ids",
        "/usr/local/share/pci.ids",
    ]
    .iter()
    .find_map(|path| std::fs::read_to_string(path).ok())?;

    let mut vendor_name: Option<&str> = None;
    for line in data.lines() {
        if line.starts_with('#') || line.trim().is_empty() {
            continue;
        }
        if let Some(rest) = line.strip_prefix("\t\t") {
            // 子系统行，跳过。
            let _ = rest;
            continue;
        }
        if let Some(rest) = line.strip_prefix('\t') {
            let Some((code, name)) = split_pci_line(rest) else {
                continue;
            };
            if code.eq_ignore_ascii_case(device) {
                return Some(match vendor_name {
                    Some(vendor_name) => format!("{vendor_name} {name}"),
                    None => name.to_string(),
                });
            }
            continue;
        }
        let Some((code, name)) = split_pci_line(line) else {
            continue;
        };
        if code.eq_ignore_ascii_case(vendor) {
            vendor_name = Some(name);
        }
    }
    None
}

fn split_pci_line(line: &str) -> Option<(&str, &str)> {
    let mut parts = line.splitn(2, char::is_whitespace);
    let code = parts.next()?;
    let name = parts.next()?.trim();
    (!code.is_empty() && !name.is_empty()).then_some((code, name))
}

/// 没有 `pci.ids` 时至少说明这是哪家的驱动。
fn driver_label(driver: &str) -> String {
    match driver {
        "i915" | "xe" => "Intel 核芯显卡",
        "amdgpu" | "radeon" => "AMD 显卡",
        "nvidia" => "NVIDIA 显卡",
        "nouveau" => "NVIDIA 显卡（nouveau）",
        "virtio_gpu" => "virtio 虚拟显卡",
        "vmwgfx" => "VMware 虚拟显卡",
        "vboxvideo" => "VirtualBox 虚拟显卡",
        "qxl" | "bochs-drm" => "QEMU 虚拟显卡",
        "simpledrm" | "efifb" | "vesafb" => "固件帧缓冲",
        other => other,
    }
    .to_string()
}

fn connectors(card: &str) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir("/sys/class/drm") else {
        return Vec::new();
    };
    let prefix = format!("{card}-");
    let mut connectors: Vec<PathBuf> = entries
        .flatten()
        .filter(|entry| entry.file_name().to_string_lossy().starts_with(&prefix))
        .map(|entry| entry.path())
        .collect();
    connectors.sort();
    connectors
}

fn uevent_field(uevent: &str, key: &str) -> Option<String> {
    uevent.lines().find_map(|line| {
        let (name, value) = line.split_once('=')?;
        (name.trim() == key).then(|| value.trim().to_string())
    })
}

// ---------------------------------------------------------------- 声卡

/// `/proc/asound/cards` 列出全部声卡，codec 文件能认出板载声卡的型号。
fn sound_cards() -> Vec<SoundDevice> {
    let Ok(text) = std::fs::read_to_string("/proc/asound/cards") else {
        return Vec::new();
    };
    text.lines()
        .filter_map(|line| {
            // ` 0 [PCH            ]: HDA-Intel - HDA Intel PCH`
            let (index, rest) = line.split_once('[')?;
            let index: u32 = index.trim().parse().ok()?;
            let (_, rest) = rest.split_once("]:")?;
            let (_, card_name) = rest.split_once(" - ")?;
            let card_name = card_name.trim();
            let codec = codec_name(index);
            let name = codec.as_deref().unwrap_or(card_name).trim().to_string();
            if name.is_empty() {
                return None;
            }
            Some(SoundDevice {
                vendor: codec.as_deref().and_then(codec_vendor),
                name,
            })
        })
        .collect()
}

/// codec 文件首行形如 `Codec: Realtek ALC256`。
fn codec_name(index: u32) -> Option<String> {
    let text = std::fs::read_to_string(format!("/proc/asound/card{index}/codec#0")).ok()?;
    text.lines().find_map(|line| {
        let value = line.strip_prefix("Codec:")?.trim();
        (!value.is_empty()).then(|| value.to_string())
    })
}

/// 从 `Realtek ALC256` 这样的名字里取出厂商。
fn codec_vendor(codec: &str) -> Option<String> {
    let vendor = codec.split_whitespace().next()?;
    (!vendor.is_empty() && vendor != "Codec").then(|| vendor.to_string())
}

// ---------------------------------------------------------------- 网卡

fn net_adapters() -> Vec<NetAdapter> {
    let Ok(entries) = std::fs::read_dir("/sys/class/net") else {
        return Vec::new();
    };
    let mut adapters: Vec<NetAdapter> = entries
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().to_string();
            // 跳过回环、容器网桥与隧道等虚拟接口，只保留物理网卡。
            if name == "lo"
                || [
                    "veth", "docker", "br-", "virbr", "vmnet", "tun", "tap", "wg", "zt",
                    "tailscale",
                ]
                .iter()
                .any(|prefix| name.starts_with(prefix))
            {
                return None;
            }
            let base = entry.path();
            let mac = read_trimmed(base.join("address"))
                .map(|mac| mac.to_ascii_uppercase())
                .filter(|mac| !mac.is_empty() && mac != "00:00:00:00:00:00");
            let state = read_trimmed(base.join("operstate")).unwrap_or_default();
            let flags = read_trimmed(base.join("flags"))
                .and_then(|flags| u64::from_str_radix(flags.trim_start_matches("0x"), 16).ok());
            // IFF_UP（0x1）表示管理员启用；operstate 才代表链路是否连通。
            let admin_up = flags.map(|flags| flags & 0x1 != 0).unwrap_or(state == "up");
            let wireless = base.join("wireless").exists() || name.starts_with("wl");
            Some(NetAdapter {
                name,
                mac,
                connection: Some(
                    if wireless {
                        "无线网卡"
                    } else {
                        "以太网"
                    }
                    .to_string(),
                ),
                // 无线网卡的 speed 不可读，有线网卡未插线时为 -1。
                speed_bps: read_number(base.join("speed"))
                    .filter(|mbps| *mbps > 0)
                    .and_then(|mbps| mbps.checked_mul(1_000_000)),
                enabled: admin_up,
                link_up: Some(state == "up"),
                max_speed_bps: None,
            })
        })
        .collect();
    adapters.sort_by(|a, b| b.enabled.cmp(&a.enabled).then_with(|| a.name.cmp(&b.name)));
    adapters
}

// ---------------------------------------------------------------- 电池

fn battery() -> Option<Battery> {
    let base = power_supply("Battery")?;
    let charge = read_number(base.join("capacity")).map(|percent| percent.min(100) as u32);
    // charge_* 的单位是 µAh，energy_* 是 µWh；用设计电压把前者换成能量。
    let micro_volt = read_number(base.join("voltage_min_design"))
        .or_else(|| read_number(base.join("voltage_now")));
    let milliwatt_hours = |energy: &str, charge_full: &str| -> Option<u32> {
        if let Some(microwatt_hours) = read_number(base.join(energy)) {
            return Some((microwatt_hours / 1000) as u32);
        }
        let charge = read_number(base.join(charge_full))?;
        let volts = micro_volt?;
        // µAh × µV = 1e-9 mWh
        Some(((charge as u128 * volts as u128) / 1_000_000_000) as u32)
    };
    let status = read_trimmed(base.join("status")).unwrap_or_default();
    Some(Battery {
        charge,
        full_mwh: milliwatt_hours("energy_full", "charge_full").filter(|value| *value > 0),
        design_mwh: milliwatt_hours("energy_full_design", "charge_full_design")
            .filter(|value| *value > 0),
        // 不少机型不提供循环次数，0 表示未上报。
        cycles: read_number(base.join("cycle_count"))
            .filter(|count| *count > 0)
            .map(|count| count as u32),
        on_ac: external_power(&status),
    })
}

/// 找指定类型的电源设备目录，例如 `Battery`。
fn power_supply(kind: &str) -> Option<PathBuf> {
    let entries = std::fs::read_dir("/sys/class/power_supply").ok()?;
    entries.flatten().find_map(|entry| {
        let base = entry.path();
        (read_trimmed(base.join("type")).as_deref() == Some(kind)).then_some(base)
    })
}

/// 是否接着外接电源：先看 AC 适配器的 online，再看电池状态兜底。
fn external_power(status: &str) -> bool {
    if matches!(status, "Charging" | "Full") {
        return true;
    }
    let Ok(entries) = std::fs::read_dir("/sys/class/power_supply") else {
        return false;
    };
    entries
        .flatten()
        .any(|entry| read_trimmed(entry.path().join("online")).as_deref() == Some("1"))
}

// ---------------------------------------------------------------- 基础读写

fn read_trimmed(path: impl AsRef<Path>) -> Option<String> {
    let text = std::fs::read_to_string(path).ok()?;
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_string())
}

fn read_number(path: impl AsRef<Path>) -> Option<u64> {
    read_trimmed(path)?.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_os_release() {
        let fields = parse_os_release(
            "NAME=\"Ubuntu\"\nPRETTY_NAME=\"Ubuntu 26.04 LTS\"\n# 注释\nVERSION_ID=26.04\n",
        );
        assert_eq!(
            fields.get("PRETTY_NAME").map(String::as_str),
            Some("Ubuntu 26.04 LTS")
        );
        assert_eq!(fields.get("VERSION_ID").map(String::as_str), Some("26.04"));
        assert!(!fields.contains_key("# 注释"));
    }

    #[test]
    fn maps_chassis_to_pc_system_type() {
        assert_eq!(pc_system_type(9), Some(2)); // Laptop
        assert_eq!(pc_system_type(23), Some(4)); // Rack Mount
        assert_eq!(pc_system_type(3), Some(1)); // Desktop
        assert_eq!(pc_system_type(99), None);
    }

    #[test]
    fn matches_partition_to_disk() {
        assert!(is_partition_of("nvme1n1p2", "nvme1n1"));
        assert!(is_partition_of("sda2", "sda"));
        assert!(is_partition_of("nvme0n1", "nvme0n1"));
        assert!(!is_partition_of("nvme1n1p2", "nvme1"));
        assert!(!is_partition_of("sdb1", "sda"));
    }

    #[test]
    fn parses_smbios_memory_device() {
        // 一条 16 GB DDR5-5600 的内存条，按类型 17 的规范偏移构造
        // （偏移从结构开头算，含 4 字节头；类型细节是 2 字节，所以速度在 0x15）。
        let mut structure = vec![0u8; 0x28];
        structure[0] = 0x11;
        structure[1] = 0x28;
        structure[0x0c..0x0e].copy_from_slice(&16_384u16.to_le_bytes());
        structure[0x10] = 1; // 插槽 -> 第 1 个字符串
        structure[0x11] = 2; // 槽位组
        structure[0x12] = 0x22; // DDR5
        structure[0x15..0x17].copy_from_slice(&5600u16.to_le_bytes());
        structure[0x17] = 3; // 厂商 -> 第 3 个字符串
        structure[0x1a] = 4; // 型号 -> 第 4 个字符串
        structure[0x20..0x22].copy_from_slice(&5200u16.to_le_bytes());

        let mut table = structure;
        table.extend_from_slice(
            b"Controller1-ChannelA-DIMM0\0BANK 0\0Crucial Technology\0CT16G56C46S5.M8G1\0\0",
        );
        table.extend_from_slice(&[0x7f, 0x04, 0x00, 0x00, 0x00]);

        let modules = parse_smbios_memory(&table);
        assert_eq!(modules.len(), 1);
        let module = &modules[0];
        assert_eq!(module.size, Some(16 * 1024 * 1024 * 1024));
        assert_eq!(module.rated_mhz, Some(5600));
        assert_eq!(module.actual_mhz, Some(5200));
        assert_eq!(module.generation.as_deref(), Some("DDR5"));
        assert_eq!(module.slot.as_deref(), Some("Controller1-ChannelA-DIMM0"));
        assert_eq!(module.part.as_deref(), Some("CT16G56C46S5.M8G1"));
        assert_eq!(module.label(), "英睿达 DDR5-5600 16.0 GB");
    }

    /// 真实固件里类型 15（系统事件日志）这类结构没有字符串，结尾是两个 0；
    /// 只跳一个 0 会让后面所有结构错位，内存条一条都读不到。
    #[test]
    fn skips_structures_without_strings() {
        let mut table = Vec::new();
        // 类型 15，长度 0x1d，没有字符串：结构末尾紧跟两个 0。
        table.extend_from_slice(&[0x0f, 0x1d, 0x00, 0x00]);
        table.extend_from_slice(&[0u8; 0x19]);
        table.extend_from_slice(&[0x00, 0x00]);
        // 紧跟一条 8 GB 的内存条。
        let mut structure = vec![0u8; 0x28];
        structure[0] = 0x11;
        structure[1] = 0x28;
        structure[0x0c..0x0e].copy_from_slice(&8_192u16.to_le_bytes());
        structure[0x10] = 1;
        structure[0x12] = 0x1a; // DDR4
        table.extend_from_slice(&structure);
        table.extend_from_slice(b"DIMM0\0\0");
        table.extend_from_slice(&[0x7f, 0x04, 0x00, 0x00, 0x00]);

        let modules = parse_smbios_memory(&table);
        assert_eq!(modules.len(), 1, "无字符串的结构不应打断遍历");
        assert_eq!(modules[0].size, Some(8 * 1024 * 1024 * 1024));
        assert_eq!(modules[0].generation.as_deref(), Some("DDR4"));
    }

    /// 空插槽（容量 0）与未知速度（0xFFFF）都不能当成真数据。
    #[test]
    fn skips_empty_slots_and_unknown_speed() {
        let empty = vec![0x11u8, 0x28, 0x00, 0x00]; // 容量字段全 0
        let mut table = empty.clone();
        table.extend_from_slice(&[0u8; 0x24]);
        table.extend_from_slice(b"\0\0");
        assert!(parse_smbios_memory(&table).is_empty());

        let mut structure = vec![0u8; 0x28];
        structure[0] = 0x11;
        structure[1] = 0x28;
        structure[0x0c..0x0e].copy_from_slice(&4_096u16.to_le_bytes());
        structure[0x15..0x17].copy_from_slice(&u16::MAX.to_le_bytes());
        structure[0x20..0x22].copy_from_slice(&0u16.to_le_bytes());
        let mut table = structure;
        table.extend_from_slice(b"\0\0");
        let modules = parse_smbios_memory(&table);
        assert_eq!(modules.len(), 1);
        assert_eq!(modules[0].rated_mhz, None);
        assert_eq!(modules[0].actual_mhz, None);
    }

    #[test]
    fn parses_edid_header_and_pnp_id() {
        // 京东方 BOE0A1F、34×21 cm 的简化 EDID。
        let mut edid = [0u8; 128];
        edid[..8].copy_from_slice(&[0x00, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x00]);
        let raw = (('B' as u16 - 64) << 10) | (('O' as u16 - 64) << 5) | ('E' as u16 - 64);
        edid[8..10].copy_from_slice(&raw.to_be_bytes());
        edid[10..12].copy_from_slice(&0x0A1Fu16.to_le_bytes());
        edid[21] = 34;
        edid[22] = 21;

        let parsed = parse_edid(&edid).expect("应能解析 EDID");
        assert_eq!(parsed.vendor, "BOE");
        assert_eq!(parsed.id, "BOE0A1F");
        let inch = parsed.inch.expect("应算出屏幕尺寸");
        assert!((15.0..16.5).contains(&inch), "尺寸 {inch} 不合理");
    }

    #[test]
    fn ignores_invalid_edid() {
        // 全 0（驱动未缓存 EDID 时读到的就是空文件）
        assert!(parse_edid(&[0u8; 128]).is_none());
        assert!(parse_edid(&[]).is_none());
    }

    #[test]
    fn compares_pci_addresses() {
        assert!(same_pci_address("00000000:01:00.0", "0000:01:00.0"));
        assert!(same_pci_address("0000:00:02.0", "0000:00:02.0"));
        assert!(!same_pci_address("0000:01:00.0", "0000:00:02.0"));
    }

    /// 真实读取本机 sysfs，用于在别的发行版上核对采集结果。
    #[test]
    #[ignore = "读取本机 sysfs，需要时执行 cargo test -- --ignored --nocapture"]
    fn collects_from_sysfs() {
        let summary = collect().expect("Linux 上应总能返回明细");
        println!(
            "机型={} · 系统={:?} · 版本={:?} · 内存条={:?} · 主硬盘={:?} · 显卡={:?} · 显示器={:?} · 网卡={:?} · 电池={:?}",
            summary.machine(),
            summary.os_label(),
            summary.os_build_detail(),
            summary.memory.first().map(|module| module.label()),
            summary.primary_disk.as_ref().map(|disk| disk.label()),
            summary.primary_gpu().map(|gpu| gpu.name.clone()),
            summary.monitors.first().map(|monitor| monitor.label()),
            summary.primary_net().map(|net| net.label()),
            summary.battery.as_ref().and_then(|battery| battery.charge),
        );
        for disk in &summary.disks {
            println!(
                "磁盘 {} · {:?} · {:?}",
                disk.label(),
                disk.interface,
                disk.kind
            );
        }
        for sound in &summary.sounds {
            println!("声卡 {} · {:?}", sound.label(), sound.vendor);
        }
        for net in &summary.nets {
            println!(
                "网卡 {} · {:?} · {:?} · {:?}",
                net.label(),
                net.connection,
                net.speed_bps,
                net.mac
            );
        }
        for monitor in &summary.monitors {
            println!("显示器 {} · {:?}", monitor.label(), monitor.inch);
        }
        assert!(!summary.disks.is_empty(), "应读到物理磁盘");
        assert!(summary.primary_disk.is_some(), "应定位到系统盘");
        assert!(summary.primary_gpu().is_some(), "应读到显卡");
        assert!(summary.os_label().is_some(), "应读到操作系统名称");
    }

    #[test]
    fn looks_up_pci_ids() {
        let Some(name) = pci_lookup("8086:a7a8") else {
            // 机器上没装 hwdata 时跳过，不作为失败。
            return;
        };
        assert!(
            name.to_lowercase().contains("intel"),
            "厂商应为 Intel：{name}"
        );
    }
}
