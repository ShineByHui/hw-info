# 系统硬件信息

一款用 Rust 编写的桌面硬件信息查看器，界面基于 **CPUI**（纯 CPU 渲染的即时模式 GUI 框架）构建，不依赖 GPU 或系统 WebView。

默认进入「基本信息」：整机型号、主板与 BIOS、内存条、显卡、显示器、网卡、声卡与电池的静态清单，可一键复制或导出成文本；另有「实时监控」模式查看处理器、内存、磁盘与网络的负载曲线。

![基本信息](docs/screenshots/basic.png)

## 功能

界面分两种形态，左上角两个按钮切换，选择会记住（存在 `%APPDATA%\hw-info\ui.txt`）：

- **基本信息**（默认）：只展示静态硬件清单，不轮询负载，几乎不占 CPU；顶部只有「复制」「导出」。
- **实时监控**：概览与各硬件分类的实时页面，带刷新间隔、暂停与立即刷新。

![概览](docs/screenshots/overview.png)

- **概览**：处理器 / 内存 / 存储 / 网络四张指标卡，CPU 负载曲线、内存环形仪表、系统概要与网络吞吐。
- **基本信息**：AIDA 风格的整机清单——型号、操作系统（含版本号与 26H2 之类的功能更新标识）、处理器、主板与 BIOS、内存条规格、主硬盘、主显卡、显示器、网卡、声卡与电池；下方另有内存插槽、存储设备、显示音频与固件明细。支持一键复制到剪贴板或导出为文本文件。
- **全部硬件**：按类别浏览本机检测到的所有硬件型号——处理器、内存、图形处理器、存储设备、网络适配器，以及主板与 BIOS 信息。
- **处理器**：型号、厂商、架构、物理/逻辑核心数、基准频率，总体使用率曲线，以及每个核心的实时负载。
- **内存**：物理内存占用、可用容量、使用率曲线，交换分区使用情况。
- **存储**：磁盘数量、总容量、可用空间，逐块磁盘的挂载点、文件系统、类型与占用比例。
- **网络**：累计收发、实时上下行速率、吞吐曲线，逐个网卡的地址、MAC 与连接状态。
- **系统**：操作系统与内核版本、主机名、启动时间、运行时长、平均负载；平台支持时还会列出 GPU。

顶部工具栏可切换刷新间隔（1 / 2 / 5 秒）、暂停/继续自动刷新、立即刷新一次。

![全部硬件](docs/screenshots/hardware.png)

| 处理器 | 内存 |
| --- | --- |
| ![处理器](docs/screenshots/cpu.png) | ![内存](docs/screenshots/memory.png) |

| 存储 | 网络 |
| --- | --- |
| ![存储](docs/screenshots/storage.png) | ![网络](docs/screenshots/network.png) |

![系统](docs/screenshots/system.png)

## 构建与运行

需要 Rust 1.85 或更高版本（使用 2024 edition）。

```bash
cargo run --release
```

或先构建再运行：

```bash
cargo build --release
./target/release/hw-info
```

### 运行环境

- **Linux**：需要 fontconfig 与一款中文字体（如 `fonts-noto-cjk`）。CPUI 在 Linux 上通过 fontconfig 的 `sans-serif:lang=zh-cn` 查询挑字体，程序把 `FontSet::cjk_language` 固定为 `zh-cn`，避免系统 locale 是日文/韩文时汉字被挑成别的字形。没装中文字体时中文会显示为方块。
- **Linux 优先走 X11**：GNOME 的 Wayland 会话不提供 `zxdg_decoration_manager_v1`，窗口标题栏会由 winit 自绘（sctk-adwaita），而它渲染标题只用单一字体、没有回退链，标题就会显示成方框（界面正文由 CPUI 自己排版，不受影响）。因此程序检测到 `DISPLAY` 时清掉 `WAYLAND_DISPLAY`，交给 XWayland，让窗口管理器用 Pango 画标题；没有 XWayland 时仍用 Wayland，也可设 `HW_INFO_NATIVE_WAYLAND=1` 强制原生 Wayland（此时标题可能显示为方框）。
- **macOS / Windows**：直接使用系统自带字体，无需额外配置。
- GPU 信息依赖平台支持，取不到时对应卡片会显示提示，不影响其他功能。

## 跨平台程度

三个平台的编译目标是通的（本项目在 Windows 上交叉 `cargo check` 过 `x86_64-unknown-linux-gnu` 与 `x86_64-apple-darwin`），但**型号级明细目前只有 Windows 完整**：

| 数据 | Windows | Linux | macOS |
| --- | --- | --- | --- |
| 处理器 / 内存总量 / 磁盘容量 / 网卡 | sysinfo | sysinfo | sysinfo |
| 整机型号、主板、BIOS | WMI | `/sys/class/dmi/id` | — |
| 内存条、硬盘型号、显卡显存、显示器、声卡、电池 | WMI + 注册表 | — | — |

非 Windows 平台缺少的字段在「基本信息」页显示为「—」，不会编造数据。界面形态选择按平台存放在 `%APPDATA%\hw-info`、`~/Library/Application Support/hw-info` 或 `$XDG_CONFIG_HOME/hw-info`。

## 打包

```bash
./scripts/bundle.sh                 # 当前平台的 release 包
PROFILE=debug ./scripts/bundle.sh   # debug 包
```

| 平台 | 脚本 | 产物 |
| --- | --- | --- |
| Windows（免安装） | `scripts/bundle-windows.ps1`（在 PowerShell 中执行） | `dist/hw-info-<版本>-windows-<架构>/` 与同名 `.zip` |
| Windows（安装程序） | `scripts/bundle-windows-installer.ps1` | `dist/hw-info-<版本>-win64.exe` |
| Linux | `scripts/bundle-linux.sh` | `dist/hw-info-<版本>-linux-<架构>/`（含 `.desktop`）与同名 `.tar.gz` |
| macOS | `scripts/bundle-macos.sh` | `dist/hw-info.app`；`MAKE_ZIP=1` / `MAKE_DMG=1` 另行输出 zip / dmg |

安装程序需要 Inno Setup 6.3+（`winget install --id JRSoftware.InnoSetup -e`），界面与文件清单在 `scripts/hw-info.iss`：默认装到 `D:\hw-info`（D: 不存在或不是固定磁盘时退回 `%LOCALAPPDATA%\Programs\hw-info`），数据盘不在 D: 的机器可加 `-DataDrive E:` 覆盖；可勾选桌面图标，卸载时会询问是否一并删除界面偏好。

Linux 包解压后把 `<PREFIX>`（默认 `/usr`）下的内容拷到系统根目录即可：

```bash
sudo tar -xzf hw-info-0.1.10-linux-x86_64.tar.gz -C / --strip-components=1
```

macOS 默认 ad-hoc 签名，本机可直接运行；分发给他人仍需 Developer ID 签名与公证，否则 Gatekeeper 会拦截。

exe 的图标与版本资源由 `build.rs` 调用 MSVC 的 `rc.exe` 编译 `assets/app.rc` 得到：图标来自 `src/icon.rs` 的像素算法（`cargo test -- --ignored` 可重新生成 `assets/icon.ico`），版本号跟随 `Cargo.toml`。找不到 `rc.exe` 时只丢图标，不影响构建。

还没有做 `.deb`：需要维护者信息与许可证文件，需要的话再加。

## 操作

- 左上角「基本信息 / 实时监控」切换界面形态；基本信息模式只显示一页，监控模式显示概览与六个分类页。
- 左侧导航在监控模式下切换页面。
- 右上角下拉框选择自动刷新间隔（仅监控模式）。
- 「暂停 / 继续」切换数据采集；「立即刷新」立即采样一次（仅监控模式）。
- 曲线最多保留约两分钟的历史（每次刷新记录一个采样点）。
- 「基本信息」页右上角的「复制」把整页内容复制到剪贴板，「导出」通过系统保存对话框写成 UTF-8 文本（带 BOM，记事本可直接打开）。复制与导出使用与页面完全相同的一份数据。

## 数据来源

硬件数据由 [`sysinfo`](https://crates.io/crates/sysinfo) 0.40 采集，窗口与界面由 [`cpui`](https://crates.io/crates/cpui) 0.1.3 渲染。

整机型号、内存条厂商与频率、硬盘型号、独显显存、显示器面板、声卡与电池这些 sysinfo 覆盖不到的细节，在 Windows 上通过 WMI 读取：`src/wmi.rs` 直接用 COM 接口（`ISWbemLocator` → `ISWbemServices`）执行 WQL，覆盖 `Win32_ComputerSystem`、`Win32_PhysicalMemory`、`Win32_DiskDrive`、`Win32_VideoController`、`WmiMonitorID` 等类；系统补丁号与显卡显存另从注册表读取。全部查询在本进程内完成，不启动 PowerShell 等子进程，也没有临时脚本落盘。查询在后台线程执行，界面不会因此卡住，取不到时对应条目退回 sysinfo 数据。

主板、整机与 BIOS 型号在 Linux 下读取 `/sys/class/dmi/id/`，Windows 下同样来自 WMI。

## 实现要点

- **纯 CPU 渲染**：CPUI 将整个界面绘制到位图后呈现，适合无 GPU 加速或远程环境。
- **低频重绘**：后台线程每秒唤醒一次界面，而不是持续 60 FPS 重绘，空闲时 CPU 占用很低。
- **自绘图表**：面积曲线、环形仪表、进度条都通过 CPUI 的画布 API（矩形、线段、圆、文本）绘制，不引入额外图形库。
- **系统字体与中文回退**：通过 CPUI 的 `Locale::zh_cn()` 选用简体中文字形，避免额外打包字体；Linux 上再固定 `FontSet::cjk_language`，保证按简体中文挑字，其余交给 fontconfig。
- **WMI 不用脚本**：早期版本把 PowerShell 脚本编码后交给 `powershell.exe` 执行，这种「隐藏窗口 + Base64 参数」的形态与恶意软件手法重合，容易被 EDR 拦截。现在改为直接调用 WMI 的 COM 自动化接口（`windows` crate 已随 sysinfo 进入依赖树，未新增包），顺带把采集耗时从 7–10 秒降到约 2 秒。
- **显存取 64 位值**：WMI 的 `AdapterRAM` 是 32 位字段，8 GB 显存会溢出；DXGI 报的是可用显存（约 7.8 GB）。因此读注册表里驱动声明的 `qwMemorySize`。

## 项目结构

```
build.rs        # 把 assets/app.rc（图标 + 版本信息）编译成 Windows 资源
assets/
├── app.rc      # Windows 资源脚本
└── icon.ico    # 由 src/icon.rs 生成，供 exe 与安装包使用
src/
├── main.rs      # 入口：窗口选项、主题、应用图标
├── app.rs       # 应用状态、数据采集、刷新节奏、页面路由
├── pages.rs     # 侧边栏、顶部工具栏与八个页面
├── ui_kit.rs    # 统计卡、进度条、面积图、环形仪表等组件
├── icon.rs      # 应用图标像素算法（窗口图标与 .ico 共用）
├── info.rs      # 「基本信息」页的数据模型（渲染、复制、导出共用）
├── summary.rs   # 整机明细（调用 WMI 组装数据，后台采集）
├── wmi.rs       # WMI/COM 与注册表访问封装（仅 Windows）
├── dmi.rs       # 主板与 BIOS 型号（DMI/SMBIOS）
└── format.rs    # 字节/速率/时长/日期/百分比等格式化
```

## 开发小技巧

启动时可用环境变量直接打开某个页面，便于截图或调试：

```bash
HW_INFO_TAB=1 cargo run   # 0 概览 · 1 基本信息 · 2 全部硬件 · 3 处理器 · 4 内存 · 5 存储 · 6 网络 · 7 系统
```

`summary` 模块附带一个可选的集成测试，真实访问一次 WMI，用来确认字段解析在本机可用：

```bash
cargo test -- --ignored --nocapture
```

## 版本

v0.1.11
