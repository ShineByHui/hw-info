//! 数字与时间的显示格式。

use cpui::{Color, Theme};

/// 把字节数格式化成 B / KB / MB / GB / TB（1024 进制）。
pub fn fmt_bytes(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{bytes} B")
    } else if value >= 100.0 {
        format!("{value:.0} {}", UNITS[unit])
    } else {
        format!("{value:.1} {}", UNITS[unit])
    }
}

/// 网络速率：字节每秒。
pub fn fmt_rate(bytes_per_second: f64) -> String {
    if !bytes_per_second.is_finite() || bytes_per_second < 0.5 {
        return "0 B/s".to_string();
    }
    format!("{}/s", fmt_bytes(bytes_per_second.round() as u64))
}

/// 把秒数格式化成中文时长。
pub fn fmt_uptime(seconds: u64) -> String {
    let days = seconds / 86_400;
    let hours = seconds % 86_400 / 3_600;
    let minutes = seconds % 3_600 / 60;
    if days > 0 {
        format!("{days} 天 {hours} 小时")
    } else if hours > 0 {
        format!("{hours} 小时 {minutes} 分")
    } else if minutes > 0 {
        format!("{minutes} 分钟")
    } else {
        format!("{seconds} 秒")
    }
}

/// Unix 时间戳格式化成 UTC 日期时间（不依赖时区库）。
pub fn fmt_unix_utc(seconds: u64) -> String {
    let days = (seconds / 86_400) as i64;
    let rem = seconds % 86_400;
    let (year, month, day) = civil_from_days(days);
    format!(
        "{year:04}-{month:02}-{day:02} {:02}:{:02} UTC",
        rem / 3_600,
        rem % 3_600 / 60
    )
}

/// Howard Hinnant 的 `civil_from_days` 算法。
pub(crate) fn civil_from_days(days_since_epoch: i64) -> (i64, u32, u32) {
    let z = days_since_epoch + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let year = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if month <= 2 { year + 1 } else { year }, month, day)
}

/// 按负载高低选择颜色：正常用强调色，较高用警告色，很高用危险色。
pub fn load_color(theme: &Theme, fraction: f64) -> Color {
    if fraction >= 0.90 {
        theme.danger
    } else if fraction >= 0.70 {
        theme.warning
    } else {
        theme.accent
    }
}

/// 百分比文本，保留一位小数。
pub fn fmt_percent(fraction: f64) -> String {
    format!("{:.1}%", fraction.clamp(0.0, 1.0) * 100.0)
}

/// 整数：每三位加一个逗号，便于阅读较大的计数。
pub fn fmt_uint(value: u64) -> String {
    let digits = value.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    let len = digits.len();
    for (i, ch) in digits.chars().enumerate() {
        if i > 0 && (len - i) % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

/// 厂商标称容量的十进制写法（512 GB / 1 TB），与硬盘型号的标注一致。
///
/// 系统里报的是 1024 进制容量（512 GB 的盘显示 477 GB），这里换算成
/// 硬盘包装上印的数字，便于与型号对应。
pub fn fmt_capacity_decimal(bytes: u64) -> String {
    let gigabytes = bytes as f64 / 1_000_000_000.0;
    if gigabytes >= 1000.0 {
        let text = format!("{:.1}", gigabytes / 1000.0);
        format!("{} TB", text.trim_end_matches(".0"))
    } else {
        format!("{gigabytes:.0} GB")
    }
}

/// 网络链路的最大传输速率（bit/s），换算成字节每秒并附上原始 bit 单位：
/// 1 Gbps → `125 MB/s（1.0 Gbps）`，2.4 Gbps → `300.3 MB/s（2.4 Gbps）`。
/// 网络速率按十进制换算。
pub fn fmt_link_speed(bits_per_second: u64) -> String {
    let bytes = bits_per_second as f64 / 8.0;
    let bytes_text = if bytes >= 1_000_000_000.0 {
        format!("{:.1} GB/s", bytes / 1e9)
    } else if bytes >= 1_000_000.0 {
        let mb = bytes / 1e6;
        let text = format!("{mb:.1}");
        let text = text.strip_suffix(".0").unwrap_or(&text);
        format!("{text} MB/s")
    } else if bytes >= 1_000.0 {
        let kb = bytes / 1e3;
        let text = format!("{kb:.1}");
        let text = text.strip_suffix(".0").unwrap_or(&text);
        format!("{text} KB/s")
    } else {
        format!("{bytes:.0} B/s")
    };
    let bits_text = if bits_per_second >= 1_000_000_000 {
        format!("{:.1} Gbps", bits_per_second as f64 / 1e9)
    } else if bits_per_second >= 1_000_000 {
        format!("{:.0} Mbps", bits_per_second as f64 / 1e6)
    } else if bits_per_second >= 1_000 {
        format!("{:.0} Kbps", bits_per_second as f64 / 1e3)
    } else {
        format!("{bits_per_second} bps")
    };
    format!("{bytes_text}（{bits_text}）")
}

/// 频率（MHz）格式化为 GHz。
pub fn fmt_freq(mhz: u64) -> String {
    if mhz == 0 {
        "—".to_string()
    } else {
        format!("{:.2} GHz", mhz as f64 / 1000.0)
    }
}

/// 磁盘类型的中文名称。
pub fn disk_kind(kind: &sysinfo::DiskKind) -> &'static str {
    match kind {
        sysinfo::DiskKind::SSD => "固态硬盘",
        sysinfo::DiskKind::HDD => "机械硬盘",
        _ => "磁盘",
    }
}
