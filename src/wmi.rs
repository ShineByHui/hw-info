//! Windows WMI 与注册表的薄封装。
//!
//! 之前的实现把一段 PowerShell 脚本编码进二进制再交给 `powershell.exe` 执行。
//! 这种做法（隐藏窗口 + Base64 参数）与恶意软件的常见手法高度重合，在企业环境
//! 里容易被 EDR 或杀毒软件拦截。这里改为直接调用 WMI 的 COM 自动化接口：
//! `ISWbemLocator` → `ISWbemServices` → `ISWbemObjectSet`，全程在本进程内完成，
//! 不启动子进程、不写临时脚本。
//!
//! 只封装了本项目用到的部分：按 WQL 取实例，再按属性名取标量值。

use windows::core::{BSTR, PCWSTR, PWSTR};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, IDispatch, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED,
};
use windows::Win32::System::Registry::{
    RegCloseKey, RegEnumKeyExW, RegGetValueW, RegOpenKeyExW, HKEY, HKEY_LOCAL_MACHINE, KEY_READ,
    RRF_RT_REG_DWORD, RRF_RT_REG_QWORD, RRF_RT_REG_SZ,
};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::System::Wmi::{ISWbemLocator, ISWbemObject, ISWbemServices};

/// `WbemScripting.SWbemLocator` 的 CLSID（76A64158-CB41-11D1-8B02-00600806D9B6）。
///
/// 注意不要和底层 `IWbemLocator` 的 CLSID（4590F811-…）混用：后者不支持
/// 本模块使用的自动化接口 `ISWbemLocator`，创建时会返回 E_NOINTERFACE。
const CLSID_WBEM_LOCATOR: windows::core::GUID =
    windows::core::GUID::from_u128(0x76a6_4158_cb41_11d1_8b02_0060_0806_d9b6);

/// 一个 WMI 命名空间连接。
pub struct Connection {
    services: ISWbemServices,
}

impl Connection {
    /// 连接指定命名空间，例如 `ROOT\CIMV2` 或 `ROOT\WMI`。
    pub fn open(namespace: &str) -> Option<Self> {
        unsafe {
            // 线程可能已被初始化（例如 sysinfo 内部），S_FALSE 与模式冲突都不影响使用。
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let locator: ISWbemLocator = CoCreateInstance(
                &CLSID_WBEM_LOCATOR,
                None::<&windows::core::IUnknown>,
                CLSCTX_INPROC_SERVER,
            )
            .ok()?;
            let empty = BSTR::new();
            let services = locator
                .ConnectServer(
                    &empty,
                    &BSTR::from(namespace),
                    &empty,
                    &empty,
                    &empty,
                    &empty,
                    0,
                    None::<&IDispatch>,
                )
                .ok()?;
            Some(Self { services })
        }
    }

    /// 执行 WQL 查询并取出全部实例；查询失败返回空列表。
    pub fn query(&self, wql: &str) -> Vec<Row> {
        let set = match unsafe {
            self.services.ExecQuery(
                &BSTR::from(wql),
                &BSTR::from("WQL"),
                0,
                None::<&IDispatch>,
            )
        } {
            Ok(set) => set,
            Err(_) => return Vec::new(),
        };
        let count = unsafe { set.Count() }.unwrap_or(0);
        let mut rows = Vec::with_capacity(count.max(0) as usize);
        for index in 0..count {
            if let Ok(object) = unsafe { set.ItemIndex(index) } {
                rows.push(Row { object });
            }
        }
        rows
    }
}

/// 一条 WMI 实例。
pub struct Row {
    object: ISWbemObject,
}

impl Row {
    fn property(&self, name: &str) -> Option<VARIANT> {
        unsafe {
            let properties = self.object.Properties_().ok()?;
            let property = properties.Item(&BSTR::from(name), 0).ok()?;
            property.Value().ok()
        }
    }

    /// 字符串属性；空串视为 `None`，与 WMI 的占位符一起交给上层过滤。
    pub fn text(&self, name: &str) -> Option<String> {
        let value = BSTR::try_from(&self.property(name)?).ok()?;
        let text = value.to_string();
        let text = text.trim();
        (!text.is_empty()).then(|| text.to_string())
    }

    pub fn u64(&self, name: &str) -> Option<u64> {
        u64::try_from(&self.property(name)?).ok()
    }

    pub fn u32(&self, name: &str) -> Option<u32> {
        let value = self.property(name)?;
        u32::try_from(&value)
            .ok()
            .or_else(|| u64::try_from(&value).ok().map(|number| number as u32))
    }

    pub fn boolean(&self, name: &str) -> Option<bool> {
        bool::try_from(&self.property(name)?).ok()
    }

    /// 用于 `VT_DATE`（BIOS 发布日期），返回 OLE 自动化日期。
    pub fn date(&self, name: &str) -> Option<f64> {
        f64::try_from(&self.property(name)?).ok()
    }

    /// 解析 CIM 时间字符串（`20230724000000.000000+000`）里的日期部分。
    pub fn cim_date(&self, name: &str) -> Option<String> {
        let text = BSTR::try_from(&self.property(name)?).ok()?.to_string();
        let digits: String = text.chars().take(8).collect();
        if digits.len() == 8 && digits.chars().all(|character| character.is_ascii_digit()) {
            Some(format!("{}-{}-{}", &digits[0..4], &digits[4..6], &digits[6..8]))
        } else {
            None
        }
    }
}

/// 读取注册表字符串值（`REG_SZ`）。
pub fn reg_string(path: &str, name: &str) -> Option<String> {
    let subkey = wide(path);
    let value = wide(name);
    let mut size = 0u32;
    let status = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            PCWSTR(subkey.as_ptr()),
            PCWSTR(value.as_ptr()),
            RRF_RT_REG_SZ,
            None,
            None,
            Some(&mut size),
        )
    };
    if status.0 != 0 || size == 0 {
        return None;
    }
    let mut buffer = vec![0u16; size as usize / 2 + 1];
    let mut bytes = (buffer.len() * 2) as u32;
    let status = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            PCWSTR(subkey.as_ptr()),
            PCWSTR(value.as_ptr()),
            RRF_RT_REG_SZ,
            None,
            Some(buffer.as_mut_ptr() as *mut core::ffi::c_void),
            Some(&mut bytes),
        )
    };
    if status.0 != 0 {
        return None;
    }
    let length = buffer
        .iter()
        .position(|unit| *unit == 0)
        .unwrap_or(buffer.len());
    let text = String::from_utf16(&buffer[..length]).ok()?;
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_string())
}

/// 读取注册表双字值（`REG_DWORD`）。
pub fn reg_u32(path: &str, name: &str) -> Option<u32> {
    let subkey = wide(path);
    let value = wide(name);
    let mut data = 0u32;
    let mut bytes = 4u32;
    let status = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            PCWSTR(subkey.as_ptr()),
            PCWSTR(value.as_ptr()),
            RRF_RT_REG_DWORD,
            None,
            Some(&mut data as *mut u32 as *mut core::ffi::c_void),
            Some(&mut bytes),
        )
    };
    (status.0 == 0).then_some(data)
}

/// 读取注册表四字值（`REG_QWORD`）。
fn reg_u64(path: &str, name: &str) -> Option<u64> {
    let subkey = wide(path);
    let value = wide(name);
    let mut data = 0u64;
    let mut bytes = 8u32;
    let status = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            PCWSTR(subkey.as_ptr()),
            PCWSTR(value.as_ptr()),
            RRF_RT_REG_QWORD,
            None,
            Some(&mut data as *mut u64 as *mut core::ffi::c_void),
            Some(&mut bytes),
        )
    };
    (status.0 == 0).then_some(data)
}

/// 显卡驱动在注册表里登记的显存容量，按显卡名称返回。
///
/// WMI 的 `AdapterRAM` 是 32 位字段，显存超过 4 GB 会溢出；DXGI 报的是
/// 可用显存（8 GB 的卡会显示约 7.8 GB）。显卡类键下每个实例记录着驱动声明
/// 的容量（`qwMemorySize`，64 位），与厂商标称一致。
pub fn gpu_memory() -> Vec<(String, u64)> {
    const CLASS_KEY: &str =
        "SYSTEM\\CurrentControlSet\\Control\\Class\\{4d36e968-e325-11ce-bfc1-08002be10318}";
    let path = wide(CLASS_KEY);
    let mut key = HKEY::default();
    let status = unsafe {
        RegOpenKeyExW(
            HKEY_LOCAL_MACHINE,
            PCWSTR(path.as_ptr()),
            Some(0),
            KEY_READ,
            &mut key,
        )
    };
    if status.0 != 0 {
        return Vec::new();
    }

    let mut found = Vec::new();
    for index in 0..64 {
        let mut name = [0u16; 64];
        let mut length = name.len() as u32;
        let status = unsafe {
            RegEnumKeyExW(
                key,
                index,
                Some(PWSTR(name.as_mut_ptr())),
                &mut length,
                None,
                None,
                None,
                None,
            )
        };
        if status.0 != 0 {
            break;
        }
        // 显卡实例是 0000、0001 这样的四位数字子键。
        let subkey = String::from_utf16_lossy(&name[..length as usize]);
        if subkey.len() != 4 || !subkey.chars().all(|character| character.is_ascii_digit()) {
            continue;
        }
        let full = format!("{CLASS_KEY}\\{subkey}");
        let Some(description) = reg_string(&full, "DriverDesc") else {
            continue;
        };
        let Some(bytes) = reg_u64(&full, "HardwareInformation.qwMemorySize") else {
            continue;
        };
        found.push((description, bytes));
    }
    unsafe {
        let _ = RegCloseKey(key);
    }
    found
}

/// 各网卡驱动支持的最高速率（bit/s），按驱动描述（`DriverDesc`）索引。
///
/// 网线未插或链路断开时 WMI / `MSFT_NetAdapter` 都不报协商速率，但驱动注册表
/// 里的「连接速度和双工模式」（`*SpeedDuplex`）仍列出支持的档位，取最大值
/// 即网卡的硬件上限（例如千兆网卡 → 1 Gbps）。
pub fn net_max_speeds() -> Vec<(String, u64)> {
    const CLASS_KEY: &str =
        "SYSTEM\\CurrentControlSet\\Control\\Class\\{4d36e972-e325-11ce-bfc1-08002be10318}";
    let path = wide(CLASS_KEY);
    let mut key = HKEY::default();
    let status = unsafe {
        RegOpenKeyExW(
            HKEY_LOCAL_MACHINE,
            PCWSTR(path.as_ptr()),
            Some(0),
            KEY_READ,
            &mut key,
        )
    };
    if status.0 != 0 {
        return Vec::new();
    }

    let mut found = Vec::new();
    for index in 0..64 {
        let mut name = [0u16; 64];
        let mut length = name.len() as u32;
        let status = unsafe {
            RegEnumKeyExW(
                key,
                index,
                Some(PWSTR(name.as_mut_ptr())),
                &mut length,
                None,
                None,
                None,
                None,
            )
        };
        if status.0 != 0 {
            break;
        }
        let subkey = String::from_utf16_lossy(&name[..length as usize]);
        if subkey.len() != 4 || !subkey.chars().all(|character| character.is_ascii_digit()) {
            continue;
        }
        let full = format!("{CLASS_KEY}\\{subkey}");
        let Some(description) = reg_string(&full, "DriverDesc") else {
            continue;
        };
        let enum_path = format!("{full}\\Ndi\\Params\\*SpeedDuplex\\Enum");
        let mut best = 0u64;
        for option in 0..40 {
            if let Some(text) = reg_string(&enum_path, &option.to_string()) {
                if let Some(speed) = parse_speed_text(&text) {
                    best = best.max(speed);
                }
            }
        }
        if best > 0 {
            found.push((description, best));
        }
    }
    unsafe {
        let _ = RegCloseKey(key);
    }
    found
}

/// 从驱动选项文本里取速率，例如 `1.0 Gbps 全双工` → 1 Gbps。
fn parse_speed_text(text: &str) -> Option<u64> {
    let upper = text.to_ascii_uppercase();
    for (unit, multiplier) in [
        ("GBPS", 1_000_000_000u64),
        ("MBPS", 1_000_000),
        ("KBPS", 1_000),
    ] {
        let Some(position) = upper.find(unit) else {
            continue;
        };
        let number: String = upper[..position]
            .trim_end()
            .chars()
            .rev()
            .take_while(|character| character.is_ascii_digit() || *character == '.')
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect();
        if let Ok(value) = number.parse::<f64>() {
            return Some((value * multiplier as f64).round() as u64);
        }
    }
    None
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}
