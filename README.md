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
- **关于**：两种形态下都能点左侧底部状态卡片版本号旁的「?」进入（不占导航位），展示应用简介与版本、作者及 GitHub 仓库地址 `https://github.com/ShineByHui/hw-info.git`，可一键用默认浏览器打开或复制地址。

![关于](docs/screenshots/about.png)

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

三个平台的编译目标是通的（本项目在 Windows 上交叉 `cargo check` 过 `x86_64-unknown-linux-gnu` 与 `x86_64-apple-darwin`）。型号级明细三个平台都有，数据源不同：

| 数据 | Windows | Linux | macOS |
| --- | --- | --- | --- |
| 处理器 / 内存总量 / 磁盘容量 / 网卡 | sysinfo | sysinfo | sysinfo |
| 整机型号、主板、BIOS | WMI | `/sys/class/dmi/id` | `sysctl` + `SPHardwareDataType` |
| 硬盘型号与介质类型 | `Win32_DiskDrive` | `/sys/block` | `SPNVMeDataType` / `SPSerialATADataType` |
| 显卡型号、分辨率、显存 | WMI + 注册表 | `/sys/class/drm` + `pci.ids`，NVIDIA 走 `nvidia-smi` | `SPDisplaysDataType`（统一内存没有独立显存读数） |
| 显示器面板、尺寸 | `WmiMonitorID` | 连接器 EDID | `SPDisplaysDataType` + CoreGraphics（Apple Silicon 读不到 EDID） |
| 声卡 | `Win32_SoundDevice` | `/proc/asound` | `SPAudioDataType` |
| 电池容量、损耗、循环次数 | WMI | `/sys/class/power_supply` | `SPPowerDataType` + `ioreg` |
| 内存条 | `Win32_PhysicalMemory` | SMBIOS 表（首次点击授权，之后读缓存） | `SPMemoryDataType`（Apple Silicon 为板载单条，无插槽与频率） |
| 操作系统版本 | WMI + 注册表 | `/etc/os-release` + 内核版本 | `sysctl kern.osproductversion` / `kern.osversion` |

Linux 上所有数据都来自内核暴露的标准接口，不调用 `dmidecode`、`lspci` 这类需要另装、参数又随版本变化的工具，换发行版、进容器或虚拟机都不会成片失效；读不到的字段显示为「—」，不编造数据。两处例外：内存条要读只有 root 能打开的 SMBIOS 表（下面的「内存条授权」一节）；当前刷新率 DRM 没有暴露（`/sys/class/drm` 只有模式列表），因此 Linux 上刷新率显示为「—」，而不是拿 EDID 的首选时序去猜。界面形态选择按平台存放在 `%APPDATA%\hw-info`、`~/Library/Application Support/hw-info` 或 `$XDG_CONFIG_HOME/hw-info`。

macOS 上九类数据合并成一次 `system_profiler -json` 调用（本机实测约 0.3 秒），配合 `sysctl` 与 `ioreg`，同样不依赖任何第三方工具：system_profiler 是系统自带、路径固定，ioreg 只用于补 `system_profiler` 不提供的电池 mWh 容量。Apple Silicon 没有可换内存条、没有独立显存，也读不到 EDID，因此内存条按「板载内存」、显存按「统一内存」处理，屏幕尺寸改由 CoreGraphics 的物理尺寸换算，而不是猜一个值。

### 内存条授权（Linux）

SMBIOS 结构表 `/sys/firmware/dmi/tables/DMI` 由内核固定成 `0400 root`，普通用户读不到，所以内存插槽默认只有总容量。进入「基本信息」可以看到卡片里有一个**授权读取内存条**按钮：

1. 点击后由桌面自带的 polkit 认证代理弹出系统密码框；
2. 应用通过 `pkexec` 重新执行自己，子进程只做一件事——把表写到 stdout（`hw-info --dump-dmi`），写完即退出；
3. 主进程把结果缓存到 `$XDG_CACHE_HOME/hw-info/smbios-dmi.bin`（`0600`，因为表里含主板序列号），随后刷新界面。之后启动直接读缓存，不再弹窗；
4. 取消授权不算错误，卡片保持原样（旧数据不受影响）；失败时按钮下方会显示原因；
5. 卡片底部常驻一个**重新读取**按钮：换过内存条、改过 BIOS 之后点它，会重新授权、重新读固件并覆盖旧缓存——不需要手动找缓存文件删。

主进程始终以普通用户身份运行，提权只发生在那个临时的只读子进程里，也没有常驻的 setuid 程序。缓存只用于省掉每次启动的密码框，内容随时可以被「重新读取」覆盖。

没有 polkit 的环境（纯 tty、精简桌面）会提示手动执行一次：

```bash
sudo /path/to/hw-info --dump-dmi > ~/.cache/hw-info/smbios-dmi.bin
```

## 打包

```bash
./scripts/bundle.sh                 # 当前平台的 release 包
PROFILE=debug ./scripts/bundle.sh   # debug 包
```

| 平台 | 脚本 | 产物 |
| --- | --- | --- |
| Windows（免安装） | `scripts/bundle-windows.ps1`（在 PowerShell 中执行） | `dist/hw-info-<版本>-windows-<架构>/` 与同名 `.zip` |
| Windows（安装程序） | `scripts/bundle-windows-installer.ps1` | `dist/hw-info-<版本>-win64.exe` |
| Linux（压缩包） | `scripts/bundle-linux.sh` | `dist/hw-info-<版本>-linux-<架构>/`（含 `.desktop` 与图标）与同名 `.tar.gz` |
| Linux（Debian/Ubuntu） | `scripts/bundle-deb.sh` | `dist/hw-info_<版本>-1_<架构>.deb` |
| macOS（应用包） | `scripts/bundle-macos.sh` | `dist/hw-info.app`；`MAKE_ZIP=1` 另行输出 zip，`MAKE_DMG=1` 生成 dmg |
| macOS（磁盘映像） | `scripts/bundle-dmg.sh` | `dist/hw-info-<版本>-macos.dmg`（内含 `.app` 与「应用程序」快捷方式） |

macOS 的 dmg 用系统自带的 `hdiutil` 与 `ditto` 制作，不需要证书或第三方工具：

```bash
./scripts/bundle-dmg.sh                 # 构建 + ad-hoc 签名后打 dmg
SKIP_BUNDLE=1 ./scripts/bundle-dmg.sh   # 复用 dist/hw-info.app，只重新打 dmg
REMOVE_APP=1 ./scripts/bundle-dmg.sh    # 打完删掉 dist/hw-info.app
```

拷贝 `.app` 用 `ditto` 而不是 `cp -R`：后者可能丢扩展属性，复制出来的 app 签名会失效，Gatekeeper 评估不过。打好的 app 默认留在 `dist/`，方便本地直接运行。

dmg 文件名保持 ASCII（`hw-info-<版本>-macos.dmg`）；包内应用名与挂载卷名跟随系统首选语言：简体中文环境是 `系统硬件信息.app`，其余环境是 `hw-info.app`，也可以用 `PRODUCT_NAME=...` 覆盖。`Info.plist` 的 `CFBundleDisplayName` 用同一个名字。

安装程序需要 Inno Setup 6.3+（`winget install --id JRSoftware.InnoSetup -e`），界面与文件清单在 `scripts/hw-info.iss`：默认装到 `D:\hw-info`（D: 不存在或不是固定磁盘时退回 `%LOCALAPPDATA%\Programs\hw-info`），数据盘不在 D: 的机器可加 `-DataDrive E:` 覆盖；可勾选桌面图标，卸载时会询问是否一并删除界面偏好。

Linux 包解压后把 `<PREFIX>`（默认 `/usr`）下的内容拷到系统根目录即可：

```bash
sudo tar -xzf hw-info-<版本>-linux-x86_64.tar.gz -C / --strip-components=1
```

Debian / Ubuntu 用 `bundle-deb.sh` 直接出安装包，不需要 root 打包，也不需要 `debuild` 那套：

```bash
./scripts/bundle-deb.sh              # 只打包
./scripts/bundle-deb.sh --install    # 打包后直接 apt 安装/升级（会要 sudo 密码）
sudo apt install ./dist/hw-info_<版本>-1_amd64.deb   # 与上一行等价，手动写
sudo apt remove hw-info              # 卸载
```

**升级不要双击 .deb**。Ubuntu 把 `.deb` 的默认打开程序设成了「应用中心」（App Center，本身是个 snap），它对本地包只做「安装」这一件事：按包名查一下，发现 `hw-info` 已经装过，就直接显示为已安装、不再提供任何按钮，也不比较版本——所以双击旧版本覆盖新版本、或双击新版本升级，都不会有任何提示。升级要用 `apt`，它才会做版本比较：新的就升、相同就提示「已经是最新版」、更旧的则拒绝降级。

想要双击就能升降级的图形界面，可以装 GDebi（`sudo apt install gdebi`，右键 .deb → 打开方式 → GDebi，勾上「总是使用」）。`--install` 参数就是给不想敲路径的人准备的，构建完自动执行 `apt-get install`。

包里装的是 `/usr/bin/hw-info`、桌面入口、256×256 图标与文档（README、copyright、changelog），装完即可在应用菜单里找到「系统硬件信息」，也能直接敲 `hw-info`。两个可选覆盖：`DEB_VERSION=0.1.16-2` 改 Debian 版本号（只重打包不改代码时用），`MAINTAINER="名字 <邮箱>"` 改维护者（默认取 `git log -1` 的作者）。

依赖分两部分：`dpkg-shlibdeps` 自动算出的 ELF 直接依赖（`libc6`、`libgcc-s1`），加上脚本里手写的 dlopen 依赖（`libfontconfig1`、`libx11-6`、`libx11-xcb1`、`libxcursor1`、`libxi6`、`libxkbcommon0`、`libxkbcommon-x11-0`、`libwayland-client0`）——这些库是 winit 与 fontconfig 在运行时用 `dlopen` 加载的，ELF 里没有记录，不写就会被 `apt` 漏装。`fonts-noto-cjk` 与 `pkexec | policykit-1` 放在 `Recommends`（没有中文字体界面会显示方块，内存条授权需要 `pkexec`）。

注意包里的 `libc6` 下限来自**打包机器**的 glibc（在 Ubuntu 26.04 上打出来是 `>= 2.43`，装不进 24.04）。要给更老的发行版用，就在那个发行版（或它的容器）里打包。

macOS 默认 ad-hoc 签名，本机可直接运行；分发给他人仍需 Developer ID 签名与公证，否则 Gatekeeper 会拦截。

exe 的图标与版本资源由 `build.rs` 调用 MSVC 的 `rc.exe` 编译 `assets/app.rc` 得到：图标来自 `src/icon.rs` 的像素算法（`cargo test -- --ignored` 可重新生成 `assets/icon.ico` 与 macOS 的 `assets/app.icns`），版本号跟随 `Cargo.toml`。找不到 `rc.exe` 时只丢图标，不影响构建。

Linux 包里的图标 `assets/icon.png` 与 `icon.ico` 同源，都由 `src/icon.rs` 的像素算法画出（从 ico 的 256×256 帧导出），没有它就退回系统主题里的通用图标。仓库目前没有 `LICENSE` 文件，所以 deb 的 `copyright` 按「保留所有权利」写；一旦放了 `LICENSE`/`LICENSE.md`/`COPYING`，脚本会把它装进 `/usr/share/doc/hw-info/` 并在 `copyright` 里指向它。

## 操作

- 左上角「基本信息 / 实时监控」切换界面形态；基本信息模式只显示一页，监控模式显示概览与六个分类页。
- 左侧导航在监控模式下切换页面。
- 右上角下拉框选择自动刷新间隔（仅监控模式）。
- 「暂停 / 继续」切换数据采集；「立即刷新」立即采样一次（仅监控模式）。
- 曲线最多保留约两分钟的历史（每次刷新记录一个采样点）。
- 「基本信息」页右上角的「复制」把整页内容复制到剪贴板，「导出」通过系统保存对话框写成 UTF-8 文本（带 BOM，记事本可直接打开）。复制与导出使用与页面完全相同的一份数据。
- 左侧底部状态卡片的版本号旁有「?」入口：点击进入「关于」页；已在关于页时问号高亮，再点一次回到进入前的页面。关于页展示作者与 GitHub 仓库地址，「在浏览器中打开」交给系统默认浏览器（macOS `open`、Linux `xdg-open`、Windows `ShellExecuteW`，都不经过命令行窗口），「复制地址」把链接写入剪贴板。该页不参与刷新，两种界面形态下都保持静态。

## 数据来源

硬件数据由 [`sysinfo`](https://crates.io/crates/sysinfo) 0.40 采集，窗口与界面由 [`cpui`](https://crates.io/crates/cpui) 0.1.3 渲染。

整机型号、内存条厂商与频率、硬盘型号、独显显存、显示器面板、声卡与电池这些 sysinfo 覆盖不到的细节，在 Windows 上通过 WMI 读取：`src/wmi.rs` 直接用 COM 接口（`ISWbemLocator` → `ISWbemServices`）执行 WQL，覆盖 `Win32_ComputerSystem`、`Win32_PhysicalMemory`、`Win32_DiskDrive`、`Win32_VideoController`、`WmiMonitorID` 等类；系统补丁号与显卡显存另从注册表读取。全部查询在本进程内完成，不启动 PowerShell 等子进程，也没有临时脚本落盘。查询在后台线程执行，界面不会因此卡住，取不到时对应条目退回 sysinfo 数据。

在 Linux 上同样不走外部命令：`src/linux.rs` 直接读 `/sys/block`（硬盘型号、容量、NVMe/固态标识与根分区所在的整盘）、`/sys/class/drm`（显卡、连接器、EDID 里的面板型号与尺寸）、`/proc/asound`（声卡与 codec 型号）、`/sys/class/power_supply`（电池能量、设计容量、循环次数）、`/etc/os-release`（发行版名称）。显卡型号先问 NVIDIA 驱动的 `/proc/driver/nvidia`，再查 `pci.ids`，两者都没有时退回驱动名；内存条要解析 `/sys/firmware/dmi/tables/DMI` 里的 SMBIOS 结构，这张表只有 root 能读，普通用户运行时该卡片只显示总容量。

主板、整机与 BIOS 型号在 Linux 下读取 `/sys/class/dmi/id/`，Windows 下同样来自 WMI。

## 实现要点

- **纯 CPU 渲染**：CPUI 将整个界面绘制到位图后呈现，适合无 GPU 加速或远程环境。
- **低频重绘**：后台线程每秒唤醒一次界面，而不是持续 60 FPS 重绘，空闲时 CPU 占用很低。
- **启动不等数据**：窗口出现前只读 CPU/内存、磁盘、网卡与 DMI（约 15ms）；显卡要 dlopen NVML 与枚举 Vulkan 设备（本机约 260ms），放到后台线程每 5 秒刷新一次，只把界面要用的字段送回界面；整机明细同样在后台。CPU 使用率不再为了取两次采样的差值而 `sleep` 200ms，首个刷新周期（约 1 秒）拿到真实值后把历史铺满。
- **自己完成启动通知握手**：从启动台点图标时，桌面环境会为这次启动开一个 startup-notification 序列（`DESKTOP_STARTUP_ID`），要等客户端在窗口上写 `_NET_STARTUP_ID`、或向 root 发 `_NET_STARTUP_FINISHED`，才认为「启动完了」；否则等待光标一直转到超时，窗口早已出现也照转。winit / cpui 两件事都不做，`src/x11_startup.rs` 用 x11-dl（dlopen，不新增链接依赖）在窗口登记进 `_NET_CLIENT_LIST` 后补上这两步。
- **自绘图表**：面积曲线、环形仪表、进度条都通过 CPUI 的画布 API（矩形、线段、圆、文本）绘制，不引入额外图形库。
- **系统字体与中文回退**：通过 CPUI 的 `Locale::zh_cn()` 选用简体中文字形，避免额外打包字体；Linux 上再固定 `FontSet::cjk_language`，保证按简体中文挑字，其余交给 fontconfig。
- **WMI 不用脚本**：早期版本把 PowerShell 脚本编码后交给 `powershell.exe` 执行，这种「隐藏窗口 + Base64 参数」的形态与恶意软件手法重合，容易被 EDR 拦截。现在改为直接调用 WMI 的 COM 自动化接口（`windows` crate 已随 sysinfo 进入依赖树，未新增包），顺带把采集耗时从 7–10 秒降到约 2 秒。
- **显存取 64 位值**：WMI 的 `AdapterRAM` 是 32 位字段，8 GB 显存会溢出；DXGI 报的是可用显存（约 7.8 GB）。因此读注册表里驱动声明的 `qwMemorySize`。

## 项目结构

```
build.rs        # 把 assets/app.rc（图标 + 版本信息）编译成 Windows 资源
assets/
├── app.rc      # Windows 资源脚本
├── icon.ico    # 由 src/icon.rs 生成，供 exe 与安装包使用
├── app.icns    # 同上，macOS 的 .app 图标
└── icon.png    # 同上，256×256，Linux 的桌面图标
src/
├── main.rs      # 入口：窗口选项、主题、应用图标
├── app.rs       # 应用状态、数据采集、刷新节奏、页面路由
├── about.rs     # 「关于」页的元信息（作者、GitHub 地址）与打开链接
├── pages.rs     # 侧边栏、顶部工具栏与八个页面
├── ui_kit.rs    # 统计卡、进度条、面积图、环形仪表等组件
├── icon.rs      # 应用图标像素算法（窗口图标与 .ico 共用）
├── info.rs      # 「基本信息」页的数据模型（渲染、复制、导出共用）
├── summary.rs   # 整机明细的公共模型与平台分发（后台采集）
├── wmi.rs       # WMI/COM 与注册表访问封装（仅 Windows）
├── linux.rs     # sysfs/procfs 采集：磁盘、显卡、EDID、声卡、电池（仅 Linux）
├── macos.rs     # system_profiler/sysctl/ioreg 采集：整机、磁盘、显示器、电池（仅 macOS）
├── dmi.rs       # 主板与 BIOS 型号（DMI/SMBIOS）
└── format.rs    # 字节/速率/时长/日期/百分比等格式化
```

## 开发小技巧

启动时可用环境变量直接打开某个页面，便于截图或调试：

```bash
HW_INFO_TAB=1 cargo run   # 0 概览 · 1 基本信息 · 2 全部硬件 · 3 处理器 · 4 内存 · 5 存储 · 6 网络 · 7 系统 · 8 关于
```

`summary` 模块附带一个可选的集成测试，真实走一遍当前平台的采集（Windows 访问 WMI，Linux 读 sysfs，macOS 调 system_profiler），用来确认字段解析在本机可用：

```bash
cargo test -- --ignored --nocapture
```

## 版本

v0.1.23
