//! macOS 平台采集：用 sysctl、system_profiler 与 ioreg 补齐 `sysinfo` 读不到的
//! 型号级信息。
//!
//! 与 Linux 读 sysfs、Windows 走 WMI 一样，这里只用系统自带、路径固定的接口：
//!
//! - `sysctl`：机型标识（`hw.model`）、系统版本与构建号，走 libc，不起子进程；
//! - `system_profiler -json`：整机、内存条、磁盘、显卡与显示器、声卡、网卡、电池，
//!   九类合并成一次调用（本机实测约 0.3 秒）；
//! - `ioreg`：AppleSmartBattery 的设计容量与满充容量，system_profiler 只给百分比；
//! - CoreGraphics：显示器物理尺寸。Apple Silicon 上 `IODisplayEDID` 不可读，
//!   EDID 那条路走不通，只能问窗口服务器。
//!
//! 读不到的项一律留空，由页面回退到 `sysinfo`。Apple Silicon 没有可换内存条、
//! 没有独立显存，也读不到 EDID，这几项在 Mac 上本来就是「板载」或空值，
//! 不猜一个数字填进去。

use std::collections::BTreeMap;
use std::ffi::CString;
use std::process::Command;

use crate::summary::{
    Battery, DiskDevice, GpuDevice, MemoryModule, Monitor, NetAdapter, SoundDevice, Summary,
};

/// 采集整机明细。任何一项失败都只是留空，不会整体返回 `None`
/// （除非 system_profiler 完全不可用，此时页面回退到 sysinfo）。
pub fn collect() -> Option<Summary> {
    let profile = profile(&[
        "SPHardwareDataType",
        "SPMemoryDataType",
        "SPNVMeDataType",
        "SPSerialATADataType",
        "SPStorageDataType",
        "SPDisplaysDataType",
        "SPAudioDataType",
        "SPNetworkDataType",
        "SPPowerDataType",
    ]);
    let hardware = profile
        .as_ref()
        .and_then(|json| first(json, "SPHardwareDataType"));

    let machine_name = hardware.and_then(|row| row.text("machine_name"));
    let chip =
        hardware.and_then(|row| row.text("chip_type").or_else(|| row.text("processor_name")));
    // Intel Mac 没有 chip_type，退回 sysctl 的机型标识，至少能显示 Mac14,7 这类编号。
    let machine_model = hardware
        .and_then(|row| row.text("machine_model"))
        .map(str::to_string)
        .or_else(|| sysctl("hw.model"));
    let boot_rom = hardware.and_then(|row| row.text("boot_rom_version"));

    let system_model = machine_name
        .map(|name| model_label(name, chip))
        .or_else(|| machine_model.clone());

    let (disks, primary_disk) = profile
        .as_ref()
        .map(disks)
        .unwrap_or_else(|| (Vec::new(), None));
    let (gpus, monitors) = profile.as_ref().map(graphics).unwrap_or_default();

    Some(Summary {
        system_vendor: Some("Apple".to_string()),
        system_model,
        // Mac 没有 Win32_ComputerSystem.SystemType 这种字段，留空即可。
        system_type: None,
        chassis: machine_name.and_then(pc_system_type),
        board_vendor: Some("Apple".to_string()),
        board_name: machine_model,
        bios_vendor: Some("Apple".to_string()),
        bios_version: boot_rom.map(str::to_string),
        bios_date: None,
        os_caption: sysctl("kern.osproductversion").map(|version| format!("macOS {version}")),
        os_build: sysctl("kern.osversion"),
        os_ubr: None,
        os_display_version: None,
        // 内核版本是 Linux 的概念；macOS 的构建号已经在 os_build 里。
        os_kernel: None,
        os_arch: Some("64 位".to_string()),
        memory: profile.as_ref().map(memory_modules).unwrap_or_default(),
        primary_disk,
        disks,
        gpus,
        monitors,
        sounds: profile.as_ref().map(sounds).unwrap_or_default(),
        nets: profile.as_ref().map(net_adapters).unwrap_or_default(),
        battery: profile.as_ref().and_then(battery),
    })
}

// ---------------------------------------------------------------- 系统版本

/// 整机型号的展示名，例如 `MacBook Pro (M2)`。
fn model_label(machine_name: &str, chip: Option<&str>) -> String {
    match chip.map(short_chip) {
        Some(chip) if !chip.is_empty() => format!("{machine_name} ({chip})"),
        _ => machine_name.to_string(),
    }
}

/// `Apple M2` → `M2`，避免出现「MacBook Pro (Apple M2)」这种重复。
fn short_chip(chip: &str) -> String {
    chip.strip_prefix("Apple ").unwrap_or(chip).to_string()
}

/// 机箱类型换算成与 Windows `PCSystemType` 相同的口径，
/// 这样三平台共用 `Summary::chassis_label()` 一套文案。
fn pc_system_type(machine_name: &str) -> Option<u32> {
    Some(if machine_name.contains("MacBook") {
        2
    } else if machine_name.contains("Mac Pro") {
        3
    } else {
        // iMac、Mac mini、Mac Studio 都是台式机。
        1
    })
}

// ---------------------------------------------------------------- 内存条

/// 内存条。Apple Silicon 是板载统一内存，只有厂商、代际、容量三项，
/// 没有插槽、频率与型号；Intel Mac 的字段齐全。
fn memory_modules(root: &Json) -> Vec<MemoryModule> {
    items(root, "SPMemoryDataType")
        .iter()
        .filter_map(|entry| {
            // Apple Silicon 把容量放在与数据类型同名的键里（"SPMemoryDataType": "16 GB"）。
            let size = entry
                .text("dimm_size")
                .or_else(|| entry.text("size"))
                .or_else(|| entry.text("SPMemoryDataType"))
                .and_then(parse_size)?;
            if size == 0 {
                return None;
            }
            let rated = entry.text("dimm_speed").and_then(parse_mhz);
            Some(MemoryModule {
                vendor: entry.text("dimm_manufacturer").map(str::to_string),
                part: entry.text("dimm_part_number").map(str::to_string),
                generation: entry.text("dimm_type").map(str::to_string),
                rated_mhz: rated,
                actual_mhz: rated,
                size: Some(size),
                slot: entry.text("_name").map(str::to_string),
            })
        })
        .collect()
}

/// `16 GB` / `512 MB` → 字节。Mac 上的 GB 按 GiB 计（16 GB 与 hw.memsize 一致）。
fn parse_size(text: &str) -> Option<u64> {
    let mut parts = text.split_whitespace();
    let number: f64 = parts.next()?.parse().ok()?;
    let unit = parts.next()?.to_ascii_uppercase();
    let factor = match unit.trim_end_matches('B') {
        "T" => 1024u64.pow(4),
        "G" => 1024u64.pow(3),
        "M" => 1024u64.pow(2),
        "K" => 1024,
        _ => return None,
    };
    Some((number * factor as f64).round() as u64)
}

/// `5600 MHz` → 5600；`0 MHz` 表示未上报。
fn parse_mhz(text: &str) -> Option<u32> {
    let value = text.split_whitespace().next()?.parse::<u32>().ok()?;
    (value >= 100).then_some(value)
}

// ---------------------------------------------------------------- 磁盘

/// 物理磁盘与系统盘。NVMe/SATA 给出整盘型号与容量；外置盘只在
/// `SPStorageDataType` 里出现，容量取该物理盘上最大的卷。
fn disks(root: &Json) -> (Vec<DiskDevice>, Option<DiskDevice>) {
    let mut list: Vec<DiskDevice> = Vec::new();

    for controller in items(root, "SPNVMeDataType") {
        for drive in controller
            .get("_items")
            .and_then(Json::array)
            .unwrap_or(&[])
        {
            push_internal(&mut list, drive, "NVMe", Some("固态硬盘"));
        }
    }
    for controller in items(root, "SPSerialATADataType") {
        for drive in controller
            .get("_items")
            .and_then(Json::array)
            .unwrap_or(&[])
        {
            let kind = match drive.text("spssd_solid_state_drive") {
                Some("Yes") => Some("固态硬盘"),
                Some("No") => Some("机械硬盘"),
                _ => None,
            };
            push_internal(&mut list, drive, "SATA", kind);
        }
    }

    // 外置硬盘与磁盘映像：NVMe/SATA 里没有的型号才补一条。
    let mut extra: BTreeMap<String, (u64, Option<String>, String)> = BTreeMap::new();
    for volume in items(root, "SPStorageDataType") {
        let Some(drive) = volume.get("physical_drive") else {
            continue;
        };
        let Some(model) = drive.text("device_name") else {
            continue;
        };
        if list.iter().any(|disk| disk.model.as_deref() == Some(model)) {
            continue;
        }
        let protocol = drive.text("protocol").unwrap_or_default();
        // 挂载的 dmg/模拟器镜像不是硬件。
        if protocol == "Disk Image" {
            continue;
        }
        let bytes = volume.number("size_in_bytes").unwrap_or(0);
        let kind = drive
            .text("medium_type")
            .and_then(medium_label)
            .map(str::to_string);
        let entry = extra
            .entry(model.to_string())
            .or_insert_with(|| (0, kind, protocol.to_string()));
        entry.0 = entry.0.max(bytes);
    }
    for (model, (bytes, kind, interface)) in extra {
        list.push(DiskDevice {
            model: Some(model),
            bytes: (bytes > 0).then_some(bytes),
            interface: Some(interface),
            kind,
        });
    }

    let primary = system_disk_model(root)
        .and_then(|model| {
            list.iter()
                .find(|disk| disk.model.as_deref() == Some(model.as_str()))
                .cloned()
        })
        .or_else(|| {
            list.iter()
                .max_by_key(|disk| disk.bytes.unwrap_or(0))
                .cloned()
        });

    (list, primary)
}

fn push_internal(list: &mut Vec<DiskDevice>, drive: &Json, interface: &str, kind: Option<&str>) {
    let Some(model) = drive.text("device_model").or_else(|| drive.text("_name")) else {
        return;
    };
    list.push(DiskDevice {
        model: Some(crate::summary::clean(model)),
        bytes: drive.number("size_in_bytes").filter(|bytes| *bytes > 0),
        interface: Some(interface.to_string()),
        kind: kind.map(str::to_string),
    });
}

/// 根文件系统所在物理盘的型号，用来标记「系统盘」。
fn system_disk_model(root: &Json) -> Option<String> {
    for volume in items(root, "SPStorageDataType") {
        if volume.text("mount_point") != Some("/") {
            continue;
        }
        let model = volume.get("physical_drive")?.text("device_name")?;
        return Some(crate::summary::clean(model));
    }
    None
}

fn medium_label(medium: &str) -> Option<&'static str> {
    match medium.to_ascii_lowercase().as_str() {
        "ssd" => Some("固态硬盘"),
        "hdd" | "rotational" => Some("机械硬盘"),
        _ => None,
    }
}

// ---------------------------------------------------------------- 显卡与显示器

/// 显卡与显示器面板。分辨率取物理像素，刷新率从
/// `「1440 x 900 @ 60.00Hz」` 里解析；显存在 Apple Silicon 上是统一内存，
/// 没有独立读数，保持 `None`。
fn graphics(root: &Json) -> (Vec<GpuDevice>, Vec<Monitor>) {
    let sizes = display_sizes();
    let mut gpus: Vec<GpuDevice> = Vec::new();
    let mut monitors: Vec<Monitor> = Vec::new();

    for card in items(root, "SPDisplaysDataType") {
        let name = card
            .text("sppci_model")
            .or_else(|| card.text("_name"))
            .unwrap_or("未知显卡")
            .to_string();
        let displays = card
            .get("spdisplays_ndrvs")
            .and_then(Json::array)
            .unwrap_or(&[]);

        let mut resolution: Option<String> = None;
        let mut refresh_hz: Option<u32> = None;
        let mut first_pixels: Option<String> = None;

        for display in displays {
            let pixels = display
                .text("_spdisplays_pixels")
                .map(|text| text.replace(' ', ""))
                .filter(|text| text.contains('x'));
            if first_pixels.is_none() {
                first_pixels.clone_from(&pixels);
            }
            if display.truthy("spdisplays_online") {
                if resolution.is_none() {
                    resolution.clone_from(&pixels);
                }
                if refresh_hz.is_none() {
                    refresh_hz = display
                        .text("_spdisplays_resolution")
                        .and_then(parse_refresh);
                }
            }
            if let Some(monitor) = monitor(display, &sizes) {
                // 同一块面板可能在多个显卡条目里重复出现。
                if !monitors.iter().any(|known| known.id == monitor.id) {
                    monitors.push(monitor);
                }
            }
        }
        if resolution.is_none() {
            resolution = first_pixels;
        }

        gpus.push(GpuDevice {
            name,
            // Mac 上拿不到驱动的版本号字符串，不显示。
            driver: None,
            resolution,
            refresh_hz,
            vram: None,
        });
    }
    (gpus, monitors)
}

fn monitor(display: &Json, sizes: &[(u64, u64, f32)]) -> Option<Monitor> {
    let vendor_raw =
        u16::from_str_radix(display.text("_spdisplays_display-vendor-id")?.trim(), 16).ok()?;
    let product_raw =
        u16::from_str_radix(display.text("_spdisplays_display-product-id")?.trim(), 16).ok()?;
    let vendor = pnp_id(vendor_raw);
    let pixels = display
        .text("_spdisplays_pixels")
        .map(|text| text.replace(' ', ""))
        .and_then(|text| pixels(&text));
    Some(Monitor {
        id: Some(format!("{vendor}{product_raw:04X}")),
        vendor: Some(vendor),
        inch: pixels.and_then(|(width, height)| {
            sizes
                .iter()
                .find(|(own_width, own_height, _)| *own_width == width && *own_height == height)
                .map(|(_, _, inch)| *inch)
        }),
    })
}

/// EDID 用 5 位表示字母（1 对应 A），拼出三字母的 PnP 厂商码。
/// `0x0610` 是苹果的 `APP`。
fn pnp_id(raw: u16) -> String {
    (0..3)
        .map(|index| {
            let value = ((raw >> (10 - index * 5)) & 0x1f) as u8;
            (b'A' + value.saturating_sub(1)) as char
        })
        .collect()
}

fn pixels(text: &str) -> Option<(u64, u64)> {
    let (width, height) = text.split_once('x')?;
    Some((width.trim().parse().ok()?, height.trim().parse().ok()?))
}

fn parse_refresh(text: &str) -> Option<u32> {
    let (_, rate) = text.split_once('@')?;
    let rate = rate.trim().trim_end_matches("Hz").trim();
    let value = rate.parse::<f32>().ok()?;
    (value >= 1.0).then(|| value.round() as u32)
}

/// 每块活动显示器的物理尺寸：`(物理像素宽, 物理像素高, 英寸)`。
///
/// `CGDisplayScreenSize` 的单位是毫米；像素尺寸取当前模式，Retina 下是
/// 面板的原生像素（2880×1800），与 system_profiler 报的口径一致。
fn display_sizes() -> Vec<(u64, u64, f32)> {
    use core_graphics::display::CGDisplay;

    let Ok(displays) = CGDisplay::active_displays() else {
        return Vec::new();
    };
    displays
        .into_iter()
        .filter_map(|id| {
            let display = CGDisplay::new(id);
            let mode = display.display_mode()?;
            let size = display.screen_size();
            if size.width <= 0.0 || size.height <= 0.0 {
                return None;
            }
            let inch = ((size.width * size.width + size.height * size.height).sqrt() / 25.4) as f32;
            (inch > 5.0).then(|| {
                (
                    mode.pixel_width(),
                    mode.pixel_height(),
                    (inch * 10.0).round() / 10.0,
                )
            })
        })
        .collect()
}

// ---------------------------------------------------------------- 声卡

/// 声卡列表。Continuity/iPhone 这类跨设备音频与蓝牙设备不算本机声卡；
/// 内置设备的厂商就是 Apple，名字里已经带了机型，不重复显示。
///
/// 苹果把扬声器与麦克风都算「音频设备」，页面这里按声卡口径只取输出设备，
/// 否则「主声卡」会显示成麦克风。
fn sounds(root: &Json) -> Vec<SoundDevice> {
    let devices: Vec<&Json> = items(root, "SPAudioDataType")
        .iter()
        .flat_map(|group| group.get("_items").and_then(Json::array).unwrap_or(&[]))
        .filter(|device| {
            let transport = device
                .text("coreaudio_device_transport")
                .unwrap_or_default();
            !(transport.contains("unknown")
                || transport.contains("bluetooth")
                || transport.contains("airplay"))
        })
        .collect();
    let outputs: Vec<&Json> = devices
        .iter()
        .copied()
        .filter(|device| {
            device
                .number("coreaudio_device_output")
                .is_some_and(|channels| channels > 0)
        })
        .collect();
    let devices = if outputs.is_empty() { devices } else { outputs };

    devices
        .into_iter()
        .filter_map(|device| {
            let name = device.text("_name").map(crate::summary::clean)?;
            if name.is_empty() {
                return None;
            }
            let vendor = device
                .text("coreaudio_device_manufacturer")
                .filter(|vendor| !vendor.to_ascii_lowercase().contains("apple"))
                .map(str::to_string);
            Some(SoundDevice { name, vendor })
        })
        .collect()
}

// ---------------------------------------------------------------- 网卡

fn net_adapters(root: &Json) -> Vec<NetAdapter> {
    let mut adapters: Vec<NetAdapter> = items(root, "SPNetworkDataType")
        .iter()
        .filter_map(|entry| {
            let interface = entry.text("interface")?;
            if is_virtual_interface(interface) {
                return None;
            }
            let kind = entry.text("type").unwrap_or_default();
            let connection = match kind {
                "AirPort" => "无线网卡",
                "Ethernet" => "以太网",
                other if !other.is_empty() => other,
                _ => "网络适配器",
            };
            // AirPort 的 MAC 也放在 Ethernet 子字典里。
            let mac = entry
                .get("Ethernet")
                .and_then(|ethernet| ethernet.text("MAC Address"))
                .map(|mac| mac.to_ascii_uppercase());
            let enabled = entry
                .get("ip_address")
                .and_then(Json::array)
                .is_some_and(|addresses| !addresses.is_empty());
            Some(NetAdapter {
                name: interface.to_string(),
                mac,
                connection: Some(connection.to_string()),
                // system_profiler 不报协商速率，留空由页面省略。
                speed_bps: None,
                enabled,
                link_up: Some(enabled),
                max_speed_bps: None,
            })
        })
        .collect();
    adapters.sort_by(|a, b| b.enabled.cmp(&a.enabled).then_with(|| a.name.cmp(&b.name)));
    adapters
}

/// macOS 会给隧道、隔空投送、Thunderbolt 网桥各建一个接口，它们不是网卡。
fn is_virtual_interface(name: &str) -> bool {
    [
        "utun", "awdl", "llw", "anpi", "ap1", "bridge", "gif", "stf", "vmenet", "vmnet", "lo0",
    ]
    .iter()
    .any(|prefix| name.starts_with(prefix))
}

// ---------------------------------------------------------------- 电池

/// 电池状态。台式机没有 `spbattery_information`，返回 `None`。
fn battery(root: &Json) -> Option<Battery> {
    let info = items(root, "SPPowerDataType")
        .iter()
        .find(|entry| entry.text("_name") == Some("spbattery_information"))?;

    let charge_info = info.get("sppower_battery_charge_info");
    let charge = charge_info
        .and_then(|charge| charge.number("sppower_battery_state_of_charge"))
        .map(|percent| percent.min(100) as u32);

    let health = info.get("sppower_battery_health_info");
    let cycles = health
        .and_then(|health| health.number("sppower_battery_cycle_count"))
        .filter(|count| *count > 0)
        .map(|count| count as u32);
    let health_percent = health
        .and_then(|health| health.text("sppower_battery_health_maximum_capacity"))
        .and_then(|text| text.trim_end_matches('%').trim().parse::<f64>().ok());

    let charging = charge_info.is_some_and(|charge| {
        charge.truthy("sppower_battery_is_charging")
            || charge.truthy("sppower_battery_fully_charged")
    });
    let connected = items(root, "SPPowerDataType")
        .iter()
        .find(|entry| entry.text("_name") == Some("sppower_ac_charger_information"))
        .is_some_and(|entry| entry.truthy("sppower_battery_charger_connected"));

    // system_profiler 只给百分比，容量在 IOKit 里，单位是 mAh 与 mV。
    let (design_mwh, mut full_mwh) = match ioreg_battery() {
        Some((design_mah, full_mah, millivolt)) => (
            Some(milliwatt_hours(design_mah, millivolt)).filter(|value| *value > 0),
            Some(milliwatt_hours(full_mah, millivolt)).filter(|value| *value > 0),
        ),
        None => (None, None),
    };
    // 只有健康度、读不到容量时，用设计容量乘健康度反推满充容量，
    // 保证「损耗」这一行仍然有值。
    if full_mwh.is_none() {
        full_mwh = match (design_mwh, health_percent) {
            (Some(design), Some(percent)) if percent > 0.0 && percent <= 100.0 => {
                Some((design as f64 * percent / 100.0).round() as u32)
            }
            _ => None,
        };
    }

    Some(Battery {
        charge,
        full_mwh,
        design_mwh,
        cycles,
        on_ac: connected || charging,
    })
}

/// 从 `ioreg -rn AppleSmartBattery` 里取设计容量、满充容量与电压。
fn ioreg_battery() -> Option<(u32, u32, u32)> {
    let output = Command::new("/usr/sbin/ioreg")
        .args(["-rn", "AppleSmartBattery"])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let design = ioreg_number(&text, "DesignCapacity")?;
    let full = ioreg_number(&text, "NominalChargeCapacity")
        .or_else(|| ioreg_number(&text, "AppleRawMaxCapacity"))?;
    let voltage =
        ioreg_number(&text, "AppleRawBatteryVoltage").or_else(|| ioreg_number(&text, "Voltage"))?;
    Some((design, full, voltage))
}

/// ioreg 的属性有两种写法：顶层是 `"DesignCapacity" = 5103`，
/// `BatteryData` 子字典里压成一行 `"DesignCapacity"=5103`，
/// 这里统一按「键 → 等号 → 数字」扫描，不依赖空格。
fn ioreg_number(text: &str, key: &str) -> Option<u32> {
    let needle = format!("\"{key}\"");
    for line in text.lines() {
        let Some((_, rest)) = line.split_once(&needle) else {
            continue;
        };
        let rest = rest.trim_start();
        let Some(rest) = rest.strip_prefix('=') else {
            continue;
        };
        let digits: String = rest
            .trim_start()
            .chars()
            .take_while(char::is_ascii_digit)
            .collect();
        if let Ok(value) = digits.parse() {
            return Some(value);
        }
    }
    None
}

/// mAh × mV = µWh，再除以 1000 得到 mWh。
fn milliwatt_hours(milliamp_hours: u32, millivolt: u32) -> u32 {
    ((milliamp_hours as u64 * millivolt as u64) / 1_000) as u32
}

// ---------------------------------------------------------------- 基础读写

/// `system_profiler -json` 一次取多类数据，输出按数据类型分组。
fn profile(types: &[&str]) -> Option<Json> {
    let output = Command::new("/usr/sbin/system_profiler")
        .arg("-json")
        .args(types)
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    parse_json(&String::from_utf8_lossy(&output.stdout)).ok()
}

fn items<'a>(root: &'a Json, key: &str) -> &'a [Json] {
    root.get(key).and_then(Json::array).unwrap_or(&[])
}

fn first<'a>(root: &'a Json, key: &str) -> Option<&'a Json> {
    items(root, key).first()
}

/// sysctlbyname 读字符串，例如 `hw.model` → `Mac14,7`。
fn sysctl(name: &str) -> Option<String> {
    let name = CString::new(name).ok()?;
    let mut size: libc::size_t = 0;
    // SAFETY: 传空缓冲只查询所需长度，不写入任何内存。
    let probe = unsafe {
        libc::sysctlbyname(
            name.as_ptr(),
            std::ptr::null_mut(),
            &mut size,
            std::ptr::null_mut(),
            0,
        )
    };
    if probe != 0 || size == 0 {
        return None;
    }
    let mut buffer = vec![0u8; size];
    // SAFETY: 缓冲长度由上面查询到的 size 保证。
    let read = unsafe {
        libc::sysctlbyname(
            name.as_ptr(),
            buffer.as_mut_ptr().cast(),
            &mut size,
            std::ptr::null_mut(),
            0,
        )
    };
    if read != 0 {
        return None;
    }
    buffer.truncate(size);
    let text = String::from_utf8_lossy(&buffer);
    let text = text.trim_end_matches('\0').trim();
    (!text.is_empty()).then(|| text.to_string())
}

// ---------------------------------------------------------------- JSON

/// `system_profiler -json` 的结构固定且简单，这里用一个最小解析器，
/// 不为了几棵固定的树引入 serde。
#[derive(Debug, Clone, PartialEq)]
enum Json {
    Bool(bool),
    Number(f64),
    String(String),
    Array(Vec<Json>),
    Object(Vec<(String, Json)>),
}

impl Json {
    fn get(&self, key: &str) -> Option<&Json> {
        match self {
            Json::Object(fields) => fields
                .iter()
                .find(|(name, _)| name == key)
                .map(|(_, value)| value),
            _ => None,
        }
    }

    fn text(&self, key: &str) -> Option<&str> {
        match self.get(key) {
            Some(Json::String(text)) => Some(text),
            _ => None,
        }
    }

    fn number(&self, key: &str) -> Option<u64> {
        match self.get(key) {
            Some(Json::Number(value)) if *value >= 0.0 => Some(*value as u64),
            _ => None,
        }
    }

    fn array(&self) -> Option<&[Json]> {
        match self {
            Json::Array(items) => Some(items),
            _ => None,
        }
    }

    /// system_profiler 的布尔值可能是 `true`，也可能是 `"Yes"` / `"TRUE"`；
    /// 中文系统上还会写成 `"是"`。
    fn truthy(&self, key: &str) -> bool {
        match self.get(key) {
            Some(Json::Bool(value)) => *value,
            Some(Json::Number(value)) => *value != 0.0,
            Some(Json::String(text)) => matches!(
                text.to_ascii_lowercase().as_str(),
                "yes" | "true" | "1" | "是"
            ),
            _ => false,
        }
    }
}

fn parse_json(text: &str) -> Result<Json, String> {
    let mut parser = Parser {
        bytes: text.as_bytes(),
        index: 0,
    };
    parser.value()
}

struct Parser<'a> {
    bytes: &'a [u8],
    index: usize,
}

impl<'a> Parser<'a> {
    fn value(&mut self) -> Result<Json, String> {
        self.skip_whitespace();
        match self.peek().ok_or_else(|| "JSON 提前结束".to_string())? {
            b'{' => self.object(),
            b'[' => self.array(),
            b'"' => self.string().map(Json::String),
            b't' | b'f' | b'n' => self.literal(),
            _ => self.number(),
        }
    }

    fn object(&mut self) -> Result<Json, String> {
        self.index += 1;
        let mut fields = Vec::new();
        self.skip_whitespace();
        if self.peek() == Some(b'}') {
            self.index += 1;
            return Ok(Json::Object(fields));
        }
        loop {
            self.skip_whitespace();
            let key = self.string()?;
            self.skip_whitespace();
            if self.peek() != Some(b':') {
                return Err("对象缺少冒号".to_string());
            }
            self.index += 1;
            let value = self.value()?;
            fields.push((key, value));
            self.skip_whitespace();
            match self.peek() {
                Some(b',') => self.index += 1,
                Some(b'}') => {
                    self.index += 1;
                    return Ok(Json::Object(fields));
                }
                _ => return Err("对象未正确结束".to_string()),
            }
        }
    }

    fn array(&mut self) -> Result<Json, String> {
        self.index += 1;
        let mut items = Vec::new();
        self.skip_whitespace();
        if self.peek() == Some(b']') {
            self.index += 1;
            return Ok(Json::Array(items));
        }
        loop {
            let value = self.value()?;
            items.push(value);
            self.skip_whitespace();
            match self.peek() {
                Some(b',') => self.index += 1,
                Some(b']') => {
                    self.index += 1;
                    return Ok(Json::Array(items));
                }
                _ => return Err("数组未正确结束".to_string()),
            }
        }
    }

    fn string(&mut self) -> Result<String, String> {
        if self.peek() != Some(b'"') {
            return Err("期望字符串".to_string());
        }
        self.index += 1;
        let mut text = String::new();
        while let Some(byte) = self.peek() {
            match byte {
                b'"' => {
                    self.index += 1;
                    return Ok(text);
                }
                b'\\' => {
                    self.index += 1;
                    let escape = self.peek().ok_or_else(|| "转义不完整".to_string())?;
                    self.index += 1;
                    match escape {
                        b'"' => text.push('"'),
                        b'\\' => text.push('\\'),
                        b'/' => text.push('/'),
                        b'b' => text.push('\u{8}'),
                        b'f' => text.push('\u{c}'),
                        b'n' => text.push('\n'),
                        b'r' => text.push('\r'),
                        b't' => text.push('\t'),
                        b'u' => {
                            let code = self.hex4()?;
                            // 代理对：高位 D800-DBFF 后必须再跟一个 \uDC00-\uDFFF。
                            let code = if (0xd800..0xdc00).contains(&code) {
                                if self.peek() != Some(b'\\') {
                                    return Err("代理对不完整".to_string());
                                }
                                self.index += 1;
                                if self.peek() != Some(b'u') {
                                    return Err("代理对不完整".to_string());
                                }
                                self.index += 1;
                                let low = self.hex4()?;
                                if !(0xdc00..0xe000).contains(&low) {
                                    return Err("代理对不完整".to_string());
                                }
                                0x10000 + ((code - 0xd800) << 10) + (low - 0xdc00)
                            } else {
                                code
                            };
                            let character =
                                char::from_u32(code).ok_or_else(|| "非法码点".to_string())?;
                            text.push(character);
                        }
                        _ => return Err("未知转义".to_string()),
                    }
                }
                _ => {
                    // 非 ASCII 字符按 UTF-8 原样拷贝，逐字节推进到下一个引号或反斜杠。
                    let start = self.index;
                    while let Some(next) = self.peek() {
                        if next == b'"' || next == b'\\' {
                            break;
                        }
                        self.index += 1;
                    }
                    let chunk = std::str::from_utf8(&self.bytes[start..self.index])
                        .map_err(|_| "非法 UTF-8".to_string())?;
                    text.push_str(chunk);
                }
            }
        }
        Err("字符串未结束".to_string())
    }

    fn hex4(&mut self) -> Result<u32, String> {
        if self.index + 4 > self.bytes.len() {
            return Err("\\u 不完整".to_string());
        }
        let text = std::str::from_utf8(&self.bytes[self.index..self.index + 4])
            .map_err(|_| "\\u 不是 ASCII".to_string())?;
        self.index += 4;
        u32::from_str_radix(text, 16).map_err(|_| "\\u 不是十六进制".to_string())
    }

    fn literal(&mut self) -> Result<Json, String> {
        for (text, value) in [("true", Json::Bool(true)), ("false", Json::Bool(false))] {
            if self.bytes[self.index..].starts_with(text.as_bytes()) {
                self.index += text.len();
                return Ok(value);
            }
        }
        if self.bytes[self.index..].starts_with(b"null") {
            self.index += 4;
            // null 在 system_profiler 的输出里没有实际用途，当成空对象即可。
            return Ok(Json::Object(Vec::new()));
        }
        Err("未知字面量".to_string())
    }

    fn number(&mut self) -> Result<Json, String> {
        let start = self.index;
        while let Some(byte) = self.peek() {
            if byte.is_ascii_digit() || matches!(byte, b'-' | b'+' | b'.' | b'e' | b'E') {
                self.index += 1;
            } else {
                break;
            }
        }
        let text = std::str::from_utf8(&self.bytes[start..self.index])
            .map_err(|_| "非法数字".to_string())?;
        text.parse::<f64>()
            .map(Json::Number)
            .map_err(|_| "非法数字".to_string())
    }

    fn skip_whitespace(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\t' | b'\n' | b'\r')) {
            self.index += 1;
        }
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.index).copied()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_profile_json() {
        let json = parse_json(
            r#"{"SPHardwareDataType":[{"machine_model":"Mac14,7","chip_type":"Apple M2",
               "size_in_bytes":500277792768,"online":"yes"}]}"#,
        )
        .expect("应能解析 system_profiler 输出");
        let row = first(&json, "SPHardwareDataType").expect("应有一行硬件信息");
        assert_eq!(row.text("machine_model"), Some("Mac14,7"));
        assert_eq!(row.number("size_in_bytes"), Some(500_277_792_768));
        assert!(row.truthy("online"));
    }

    #[test]
    fn decodes_json_escapes() {
        let json = parse_json(
            r#"{"name":"MacBook Pro\u58f3\u5c4f","path":"a\/b","emoji":"\ud83d\ude00"}"#,
        )
        .expect("应能解析转义");
        assert_eq!(json.text("name"), Some("MacBook Pro壳屏"));
        assert_eq!(json.text("path"), Some("a/b"));
        assert_eq!(json.text("emoji"), Some("😀"));
    }

    #[test]
    fn parses_sizes_and_speeds() {
        assert_eq!(parse_size("16 GB"), Some(16 * 1024 * 1024 * 1024));
        assert_eq!(parse_size("512 MB"), Some(512 * 1024 * 1024));
        assert_eq!(parse_size("16 GB "), Some(16 * 1024 * 1024 * 1024));
        assert_eq!(parse_size("unknown"), None);
        assert_eq!(parse_mhz("5600 MHz"), Some(5600));
        assert_eq!(parse_mhz("0 MHz"), None);
    }

    #[test]
    fn parses_display_strings() {
        assert_eq!(pixels("2880x1800"), Some((2880, 1800)));
        assert_eq!(parse_refresh("1440 x 900 @ 60.00Hz"), Some(60));
        assert_eq!(parse_refresh("1920 x 1080"), None);
        assert_eq!(pnp_id(0x0610), "APP");
    }

    #[test]
    fn composes_machine_labels() {
        assert_eq!(
            model_label("MacBook Pro", Some("Apple M2")),
            "MacBook Pro (M2)"
        );
        assert_eq!(model_label("Mac mini", None), "Mac mini");
        assert_eq!(pc_system_type("MacBook Pro"), Some(2));
        assert_eq!(pc_system_type("Mac mini"), Some(1));
        assert_eq!(pc_system_type("Mac Pro"), Some(3));
    }

    #[test]
    fn reads_ioreg_capacity() {
        let text = "  |   \"DesignCapacity\" = 5103\n  |   \"Voltage\" = 11119\n";
        assert_eq!(ioreg_number(text, "DesignCapacity"), Some(5103));
        assert_eq!(ioreg_number(text, "Voltage"), Some(11119));
        assert_eq!(ioreg_number(text, "CycleCount"), None);
        // 5103 mAh × 11.119 V ≈ 56.7 Wh
        assert_eq!(milliwatt_hours(5103, 11119), 56_740);
    }

    /// 真实跑一次采集，用于在本机核对解析结果。
    /// 会调用 system_profiler 与 ioreg，属于集成测试，默认忽略。
    #[test]
    #[ignore = "会调用 system_profiler，需要时执行 cargo test -- --ignored --nocapture"]
    fn collects_from_macos() {
        let summary = collect().expect("macOS 上应能采集到整机明细");
        println!(
            "机型={} · 系统={:?} · 版本={:?} · 内存条={:?} · 主硬盘={:?} · 显卡={:?} · 显示器={:?} · 电池={:?}",
            summary.machine(),
            summary.os_label(),
            summary.os_build_detail(),
            summary.memory.first().map(|module| module.label()),
            summary.primary_disk.as_ref().map(|disk| disk.label()),
            summary.primary_gpu().map(|gpu| gpu.name.clone()),
            summary
                .monitors
                .first()
                .map(|monitor| (monitor.label(), monitor.inch)),
            summary.battery.as_ref().and_then(|battery| battery.charge),
        );
        for disk in &summary.disks {
            println!(
                "磁盘 {} · {:?} · {:?} · {:?}",
                disk.label(),
                disk.bytes,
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
        if let Some(battery) = &summary.battery {
            println!(
                "电池 {:?}% · 满充 {:?} · 设计 {:?} · 循环 {:?} · 接电 {}",
                battery.charge, battery.full_mwh, battery.design_mwh, battery.cycles, battery.on_ac
            );
        }
        assert!(!summary.disks.is_empty(), "应读到物理磁盘");
        assert!(summary.primary_disk.is_some(), "应定位到系统盘");
        assert!(summary.primary_gpu().is_some(), "应读到显卡");
        assert!(summary.os_label().is_some(), "应读到操作系统名称");
    }
}
