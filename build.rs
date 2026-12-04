//! 构建脚本：把图标与版本信息编译成 Windows 资源并链接进可执行文件。
//!
//! Cargo 自身不支持图标，必须提供编译好的 `.res`：这里找到 MSVC 的资源
//! 编译器 `rc.exe`，把 `assets/app.rc` 编成 `.res` 后交给链接器。
//! 找不到 `rc.exe` 只会丢掉图标，不会让构建失败。

use std::{env, path::PathBuf, process::Command};

fn main() {
    println!("cargo:rerun-if-changed=assets/app.rc");
    println!("cargo:rerun-if-changed=assets/icon.ico");
    println!("cargo:rerun-if-env-changed=CARGO_PKG_VERSION");

    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    let Some(rc) = find_rc() else {
        println!("cargo:warning=未找到 rc.exe，构建产物将不带图标与版本信息");
        return;
    };

    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("cargo 会设置 OUT_DIR"));
    if let Err(error) = write_version_header(&out_dir) {
        println!("cargo:warning=写入版本头文件失败：{error}");
    }

    let res = out_dir.join("app.res");
    // 在 assets/ 下执行，app.rc 里的 "icon.ico" 与 #include 才能按相对路径找到。
    let status = Command::new(&rc)
        .current_dir("assets")
        .arg("/nologo")
        .arg("/i")
        .arg(&out_dir)
        .arg("/fo")
        .arg(&res)
        .arg("app.rc")
        .status();

    match status {
        Ok(status) if status.success() => {
            println!("cargo:rustc-link-arg-bins={}", res.display());
        }
        Ok(status) => {
            println!("cargo:warning=rc.exe 退出状态 {status}，构建产物不带图标");
        }
        Err(error) => {
            println!("cargo:warning=无法运行 {}：{error}", rc.display());
        }
    }
}

/// 写 `app_version.h`：版本号的数字与字符串形式，供 `app.rc` 的 VERSIONINFO 使用。
///
/// 版本号必须跟随 `Cargo.toml`，所以由构建脚本生成而不是手写。
fn write_version_header(out_dir: &std::path::Path) -> std::io::Result<()> {
    let version = env::var("CARGO_PKG_VERSION").unwrap_or_else(|_| "0.0.0".to_string());
    // Win32 版本字段是纯数字，去掉预发布与构建元数据后缀。
    let core = version.split(['-', '+']).next().unwrap_or("0.0.0");
    let mut parts = core.split('.').map(|part| part.parse::<u32>().unwrap_or(0));
    let major = parts.next().unwrap_or(0);
    let minor = parts.next().unwrap_or(0);
    let patch = parts.next().unwrap_or(0);

    let header = format!(
        "// 由 build.rs 依据 CARGO_PKG_VERSION 生成，请勿手工修改。\n\
         #define APP_VER_MAJOR {major}\n\
         #define APP_VER_MINOR {minor}\n\
         #define APP_VER_PATCH {patch}\n\
         #define APP_VER_STRING \"{version}\"\n"
    );
    std::fs::write(out_dir.join("app_version.h"), header)
}

/// 定位 `rc.exe`。
///
/// 它随 Windows SDK 安装，只有开发者命令提示符里才在 `PATH` 上，因此先查
/// `PATH`，再按目标架构找最新版本的 SDK。`RC` 环境变量可覆盖这两种方式。
fn find_rc() -> Option<PathBuf> {
    if let Some(explicit) = env::var_os("RC") {
        let path = PathBuf::from(explicit);
        if path.is_file() {
            return Some(path);
        }
    }

    if Command::new("rc").arg("/?").output().is_ok() {
        return Some(PathBuf::from("rc"));
    }

    let arch = match env::var("CARGO_CFG_TARGET_ARCH").as_deref() {
        Ok("aarch64") => "arm64",
        Ok("x86") => "x86",
        _ => "x64",
    };
    let kits = env::var_os("ProgramFiles(x86)").or_else(|| env::var_os("ProgramFiles"))?;
    let bin = PathBuf::from(kits).join("Windows Kits").join("10").join("bin");

    let mut versions: Vec<PathBuf> = std::fs::read_dir(bin)
        .ok()?
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.is_dir())
        .collect();
    // SDK 目录以构建号命名，按数字比较而不是字典序。
    versions.sort_by_key(|path| version_key(path));

    versions
        .into_iter()
        .rev()
        .map(|version| version.join(arch).join("rc.exe"))
        .find(|candidate| candidate.is_file())
}

fn version_key(path: &std::path::Path) -> Vec<u32> {
    path.file_name()
        .and_then(|name| name.to_str())
        .unwrap_or_default()
        .split('.')
        .filter_map(|part| part.parse().ok())
        .collect()
}
