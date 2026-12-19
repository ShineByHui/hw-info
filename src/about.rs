//! 「关于」页用到的应用元信息，以及用系统默认浏览器打开链接。

/// 作者（Git 提交身份）。
pub const AUTHOR: &str = "shine";

/// 作者的 GitHub 账号。
pub const AUTHOR_GITHUB: &str = "ShineByHui";

/// 项目仓库地址（README 与「关于」页展示的规范写法）。
pub const GITHUB_URL: &str = "https://github.com/ShineByHui/hw-info.git";

/// 用系统默认浏览器打开一个链接，不等待浏览器退出。
///
/// Windows 上直接调 `ShellExecuteW`，不经过 cmd，不会闪控制台窗口；
/// macOS 与 Linux 用系统自带的 `open` / `xdg-open`。
pub fn open_external(url: &str) -> Result<(), String> {
    #[cfg(unix)]
    {
        let program = if cfg!(target_os = "macos") {
            "open"
        } else {
            "xdg-open"
        };
        let child = std::process::Command::new(program)
            .arg(url)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .map_err(|error| format!("无法启动系统浏览器：{error}"))?;
        // 不等待浏览器退出，但要回收启动器进程，免得留下一堆僵尸进程。
        std::thread::spawn(move || {
            let mut child = child;
            let _ = child.wait();
        });
        Ok(())
    }
    #[cfg(windows)]
    {
        use windows::Win32::UI::Shell::ShellExecuteW;
        use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
        use windows::core::PCWSTR;

        let operation: Vec<u16> = "open".encode_utf16().chain(std::iter::once(0)).collect();
        let target: Vec<u16> = url.encode_utf16().chain(std::iter::once(0)).collect();
        // SAFETY: 两个字符串都以 0 结尾且在调用期间存活；没有窗口句柄传 None，
        // 参数与目录传空指针，ShellExecuteW 按文档接受这些取值。
        let result = unsafe {
            ShellExecuteW(
                None,
                PCWSTR(operation.as_ptr()),
                PCWSTR(target.as_ptr()),
                None,
                None,
                SW_SHOWNORMAL,
            )
        };
        if result.0 as isize > 32 {
            Ok(())
        } else {
            Err(format!(
                "无法启动系统浏览器（ShellExecuteW 返回 {}）",
                result.0 as isize
            ))
        }
    }
    #[cfg(not(any(windows, unix)))]
    {
        let _ = url;
        Err("当前平台不支持打开链接".to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identity_matches_public_repo() {
        assert_eq!(AUTHOR, "shine");
        assert_eq!(AUTHOR_GITHUB, "ShineByHui");
        assert_eq!(GITHUB_URL, "https://github.com/ShineByHui/hw-info.git");
    }
}
