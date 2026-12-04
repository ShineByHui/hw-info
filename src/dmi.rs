//! 通过 DMI/SMBIOS 读取主板与固件型号。
//!
//! 这些信息由固件提供，`sysinfo` 并不暴露；在 Linux 上直接读取
//! `/sys/class/dmi/id/` 下的只读属性即可，其他平台返回 `None`。

/// 主板、整机与 BIOS 的型号信息。
pub struct DmiInfo {
    pub system_vendor: Option<String>,
    pub product_name: Option<String>,
    pub product_version: Option<String>,
    pub product_family: Option<String>,
    pub board_vendor: Option<String>,
    pub board_name: Option<String>,
    pub board_version: Option<String>,
    pub bios_vendor: Option<String>,
    pub bios_version: Option<String>,
    pub bios_date: Option<String>,
}

impl DmiInfo {
    #[allow(dead_code)]
    fn is_empty(&self) -> bool {
        self.system_vendor.is_none()
            && self.product_name.is_none()
            && self.product_version.is_none()
            && self.product_family.is_none()
            && self.board_vendor.is_none()
            && self.board_name.is_none()
            && self.board_version.is_none()
            && self.bios_vendor.is_none()
            && self.bios_version.is_none()
            && self.bios_date.is_none()
    }
}

#[cfg(target_os = "linux")]
pub fn read() -> Option<DmiInfo> {
    let info = DmiInfo {
        system_vendor: field("sys_vendor"),
        product_name: field("product_name"),
        product_version: field("product_version"),
        product_family: field("product_family"),
        board_vendor: field("board_vendor"),
        board_name: field("board_name"),
        board_version: field("board_version"),
        bios_vendor: field("bios_vendor"),
        bios_version: field("bios_version"),
        bios_date: field("bios_date"),
    };
    if info.is_empty() { None } else { Some(info) }
}

#[cfg(not(target_os = "linux"))]
pub fn read() -> Option<DmiInfo> {
    None
}

#[cfg(target_os = "linux")]
fn field(name: &str) -> Option<String> {
    let text = std::fs::read_to_string(format!("/sys/class/dmi/id/{name}")).ok()?;
    let text = text.trim();
    // 固件常用这些占位符表示“未填写”。
    let placeholder = matches!(
        text,
        "" | "None" | "Unknown" | "Not Specified" | "Not Applicable" | "To Be Filled By O.E.M."
    );
    if placeholder {
        None
    } else {
        Some(text.to_string())
    }
}
