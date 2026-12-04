//! 中文字体处理。
//!
//! Windows 与 macOS 的系统字体自带中文字形，跟随 `Locale` 即可。
//! Linux 取决于发行版是否装了 CJK 字体，这里做两件事：
//! 让字体系统按 `zh-cn` 选择汉字字形（CPUI 的 `FontSet::cjk_language` 仅 Linux 生效），
//! 再把扫描到的中文字体文件追加到回退链末尾；两者都没有时由界面提示安装。

use std::path::PathBuf;

/// 常见中文字体文件的特征词，越靠前优先级越高。
#[cfg(target_os = "linux")]
const HINTS: [&str; 10] = [
    "notosanscjk",
    "notosanssc",
    "sourcehansanssc",
    "sourcehansans",
    "wqy-zenhei",
    "wqy-microhei",
    "droidsansfallback",
    "sarasa",
    "simhei",
    "msyh",
];

/// 扫描系统字体目录，返回一个可用的中文字体文件。
///
/// Windows 与 macOS 不需要，直接返回 `None`。Linux 上结果会缓存，
/// 启动时用于设置回退字体，界面判断是否提示时复用同一份结果。
pub fn cjk_font() -> Option<PathBuf> {
    #[cfg(target_os = "linux")]
    {
        static CACHE: std::sync::OnceLock<Option<PathBuf>> = std::sync::OnceLock::new();
        return CACHE.get_or_init(scan).clone();
    }
    #[cfg(not(target_os = "linux"))]
    {
        None
    }
}

/// 是否需要在界面上提示「没装中文字体」。
pub fn lacks_cjk_font() -> bool {
    cfg!(target_os = "linux") && cjk_font().is_none()
}

#[cfg(target_os = "linux")]
fn scan() -> Option<PathBuf> {
    let mut roots: Vec<PathBuf> = vec![
        PathBuf::from("/usr/share/fonts"),
        PathBuf::from("/usr/local/share/fonts"),
    ];
    if let Some(home) = std::env::var_os("HOME") {
        let home = PathBuf::from(home);
        roots.push(home.join(".local/share/fonts"));
        roots.push(home.join(".fonts"));
    }

    let mut found: Vec<(usize, PathBuf)> = Vec::new();
    for root in &roots {
        collect(root, 0, &mut found);
    }
    // 特征词越靠前越优先；同一档取路径最短的，通常是 Regular 字重。
    found.sort_by(|left, right| {
        left.0
            .cmp(&right.0)
            .then_with(|| left.1.as_os_str().len().cmp(&right.1.as_os_str().len()))
    });
    found.into_iter().next().map(|(_, path)| path)
}

#[cfg(target_os = "linux")]
fn collect(dir: &std::path::Path, depth: u8, found: &mut Vec<(usize, PathBuf)>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if depth < 3 {
                collect(&path, depth + 1, found);
            }
            continue;
        }
        let name = entry.file_name().to_string_lossy().to_lowercase();
        let is_font =
            name.ends_with(".ttf") || name.ends_with(".ttc") || name.ends_with(".otf");
        if !is_font {
            continue;
        }
        if let Some(rank) = HINTS.iter().position(|hint| name.contains(hint)) {
            found.push((rank, path));
        }
    }
}
