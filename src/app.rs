//! 应用状态：硬件数据采集、刷新节奏与页面路由。

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use cpui::{App, IconName, Ui};
use sysinfo::{CpuRefreshKind, Disks, Gpus, MemoryRefreshKind, Networks, RefreshKind, System};

use crate::pages;

/// 历史曲线保留的采样数（每秒一个，约两分钟）。
pub const HISTORY: usize = 120;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    Overview,
    Basic,
    Hardware,
    Cpu,
    Memory,
    Storage,
    Network,
    System,
    About,
}

impl Tab {
    pub const ALL: [Tab; 9] = [
        Tab::Overview,
        Tab::Basic,
        Tab::Hardware,
        Tab::Cpu,
        Tab::Memory,
        Tab::Storage,
        Tab::Network,
        Tab::System,
        Tab::About,
    ];

    /// 实时监控模式下的页面，不含「基本信息」。
    pub const MONITOR: [Tab; 7] = [
        Tab::Overview,
        Tab::Hardware,
        Tab::Cpu,
        Tab::Memory,
        Tab::Storage,
        Tab::Network,
        Tab::System,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Tab::Overview => "概览",
            Tab::Basic => "基本信息",
            Tab::Hardware => "全部硬件",
            Tab::Cpu => "处理器",
            Tab::Memory => "内存",
            Tab::Storage => "存储",
            Tab::Network => "网络",
            Tab::System => "系统",
            Tab::About => "关于",
        }
    }

    pub fn subtitle(self) -> &'static str {
        match self {
            Tab::Overview => "本机硬件与系统状态的实时概览",
            Tab::Basic => "整机型号、主板、内存条与显示音频的详细规格",
            Tab::Hardware => "逐个列出本机检测到的硬件设备与型号",
            Tab::Cpu => "处理器型号、频率与各核心负载",
            Tab::Memory => "物理内存与交换空间的使用情况",
            Tab::Storage => "磁盘容量、文件系统与读写活动",
            Tab::Network => "网卡状态、地址与实时吞吐",
            Tab::System => "操作系统、主机与固件信息",
            Tab::About => "应用信息、作者与 GitHub 仓库地址",
        }
    }

    pub fn icon(self) -> IconName {
        match self {
            Tab::Overview => IconName::Monitor,
            Tab::Basic => IconName::Laptop,
            Tab::Hardware => IconName::ListTree,
            Tab::Cpu => IconName::Cpu,
            Tab::Memory => IconName::Layers,
            Tab::Storage => IconName::HardDrive,
            Tab::Network => IconName::Wifi,
            Tab::System => IconName::Info,
            Tab::About => IconName::Info,
        }
    }
}

/// 界面的两种形态：只看静态硬件信息，或看实时监控。
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ViewMode {
    /// 只展示「基本信息」，不做负载轮询。
    Basic,
    /// 展示概览、处理器、内存等实时页面。
    Monitor,
}

impl ViewMode {
    pub fn title(self) -> &'static str {
        match self {
            ViewMode::Basic => "基本信息",
            ViewMode::Monitor => "实时监控",
        }
    }
}

/// 启动时采集一次、之后很少变化的静态信息。
pub struct StaticInfo {
    pub long_os: String,
    pub os_name: String,
    pub os_version: String,
    pub kernel: String,
    pub host: String,
    pub arch: String,
    pub cpu_brand: String,
    pub cpu_vendor: String,
    pub physical_cores: usize,
    pub boot_time: u64,
}

impl StaticInfo {
    fn collect(sys: &System) -> Self {
        let unknown = || "未知".to_string();
        let first_cpu = sys.cpus().first();
        StaticInfo {
            long_os: System::long_os_version().unwrap_or_else(|_| unknown()),
            os_name: System::name().unwrap_or_else(|_| unknown()),
            os_version: System::os_version().unwrap_or_else(|_| unknown()),
            kernel: System::kernel_version().unwrap_or_else(|_| unknown()),
            host: System::host_name().unwrap_or_else(|_| unknown()),
            arch: System::cpu_arch(),
            cpu_brand: first_cpu
                .map(|c| c.brand().trim().to_string())
                .filter(|b| !b.is_empty())
                .unwrap_or_else(|| "未知处理器".to_string()),
            cpu_vendor: first_cpu
                .map(|c| c.vendor_id().trim().to_string())
                .filter(|v| !v.is_empty())
                .unwrap_or_else(|| "未知厂商".to_string()),
            physical_cores: System::physical_core_count().unwrap_or(0),
            boot_time: System::boot_time().unwrap_or(0),
        }
    }
}

pub struct HwApp {
    pub tab: Tab,
    /// 当前界面形态，决定侧边栏显示哪些页面。
    pub mode: ViewMode,
    /// 从监控模式切回基本信息前停留的监控页。
    pub last_monitor_tab: Tab,
    pub sys: System,
    pub disks: Option<Disks>,
    pub networks: Option<Networks>,
    /// 显卡列表由后台线程采集，界面只读快照。
    pub gpus: Vec<GpuSnapshot>,
    gpus_rx: Option<std::sync::mpsc::Receiver<Vec<GpuSnapshot>>>,
    /// CPU 历史是否已用第一个真实值铺满（启动时没为基线等待，见 `new`）。
    history_seeded: bool,
    pub info: StaticInfo,
    /// 主板与固件的型号信息（仅部分平台可读取）。
    pub dmi: Option<crate::dmi::DmiInfo>,
    /// 整机型号级明细（Windows 走 WMI，Linux 读 sysfs，macOS 走 system_profiler）。
    pub summary: Option<crate::summary::Summary>,
    /// 整机明细是否仍在后台采集中。
    pub summary_loading: bool,
    summary_rx: Option<std::sync::mpsc::Receiver<crate::summary::Summary>>,
    /// 内存条授权：polkit 对话框在后台线程里跑，结果通过通道送回。
    pub memory_elevating: bool,
    memory_rx: Option<std::sync::mpsc::Receiver<Result<Vec<u8>, String>>>,
    /// 最近一次授权失败的原因，显示在内存插槽卡片里。
    pub memory_error: Option<String>,
    /// 重新读取成功后的提示，界面弹一次 toast 后清空。
    pub memory_notice: Option<String>,
    /// 点了「导出」后待写入文件的文本，等保存对话框返回路径。
    pub pending_export: Option<String>,

    pub cpu_history: VecDeque<f32>,
    pub mem_history: VecDeque<f32>,
    pub rx_history: VecDeque<f32>,
    pub tx_history: VecDeque<f32>,

    pub rx_rate: f64,
    pub tx_rate: f64,
    pub uptime: u64,
    pub load: Option<(f64, f64, f64)>,

    /// 刷新间隔（秒）。
    pub interval: u32,
    pub paused: bool,
    pub force_refresh: bool,
    pub last_tick: Instant,
    pub last_dt: f64,
    last_static: Instant,
    primed: bool,
    ticker_started: bool,
}

impl HwApp {
    pub fn new() -> Self {
        // 窗口出现之前只做毫秒级的活：CPU/内存各刷新一次、列磁盘与网卡、
        // 读 DMI。进程列表界面用不到，不枚举；显卡要加载 NVML 与 Vulkan
        // （本机约 260ms），跟整机明细一样丢到后台，先把窗口交出去。
        let mut sys = System::new_with_specifics(
            RefreshKind::nothing()
                .with_cpu(CpuRefreshKind::everything())
                .with_memory(MemoryRefreshKind::everything()),
        )
        .expect("无法读取系统信息");
        // CPU 使用率是两次采样的差值：这里只取基线，以前会 sleep 200ms 等
        // 第二次采样，界面因此白等；现在把真实值交给第一个刷新周期（约 1 秒后）。
        sys.refresh_cpu_usage();

        let disks = Disks::new_with_refreshed_list().ok();
        let networks = Networks::new_with_refreshed_list().ok();
        let gpus_rx = spawn_gpu_watcher();
        let info = StaticInfo::collect(&sys);
        let dmi = crate::dmi::read();
        // 整机明细要走一轮 WMI 查询，放到后台线程，先渲染界面。
        let summary_rx = crate::summary::spawn();
        let summary_loading = summary_rx.is_some();

        // CPU 首个周期的历史先留空，拿到第一个真实值后由 refresh 铺满。
        let mut cpu_history = VecDeque::from(vec![0.0f32; HISTORY]);
        if let Some(last) = cpu_history.back_mut() {
            *last = sys.global_cpu_usage();
        }
        let mut mem_history = VecDeque::from(vec![0.0f32; HISTORY]);
        if let Some(last) = mem_history.back_mut() {
            *last = memory_fraction(&sys);
        }

        // 允许通过环境变量直接打开某个页面，便于截图与演示。
        let env_tab = std::env::var("HW_INFO_TAB")
            .ok()
            .and_then(|value| value.parse::<usize>().ok())
            .and_then(|index| Tab::ALL.get(index).copied());
        // 默认只看基本信息；上次的选择记在用户配置里。
        let mode = env_tab
            .map(|tab| {
                if tab == Tab::Basic || tab == Tab::About {
                    ViewMode::Basic
                } else {
                    ViewMode::Monitor
                }
            })
            .unwrap_or_else(load_mode);
        let last_monitor_tab = Tab::Overview;
        let tab = match (env_tab, mode) {
            (Some(tab), _) => tab,
            (None, ViewMode::Basic) => Tab::Basic,
            (None, ViewMode::Monitor) => last_monitor_tab,
        };

        HwApp {
            tab,
            mode,
            last_monitor_tab,
            sys,
            disks,
            networks,
            gpus: Vec::new(),
            gpus_rx,
            history_seeded: false,
            info,
            dmi,
            summary: None,
            summary_loading,
            summary_rx,
            memory_elevating: false,
            memory_rx: None,
            memory_error: None,
            memory_notice: None,
            pending_export: None,
            cpu_history,
            mem_history,
            rx_history: VecDeque::from(vec![0.0f32; HISTORY]),
            tx_history: VecDeque::from(vec![0.0f32; HISTORY]),
            rx_rate: 0.0,
            tx_rate: 0.0,
            uptime: System::uptime().unwrap_or(0),
            load: read_load(),
            interval: 1,
            paused: false,
            force_refresh: false,
            last_tick: Instant::now(),
            last_dt: 1.0,
            last_static: Instant::now(),
            primed: false,
            ticker_started: false,
        }
    }

    /// 启动一个每秒唤醒界面重绘的后台线程；空闲时不连续重绘。
    fn start_ticker(&mut self, ui: &Ui<'_>) {
        if self.ticker_started {
            return;
        }
        self.ticker_started = true;
        let waker = ui.waker();
        std::thread::spawn(move || {
            loop {
                std::thread::sleep(Duration::from_secs(1));
                waker.wake();
            }
        });
    }

    /// 切换界面形态，并记住选择。
    ///
    /// 「关于」不属于任一形态，两种形态下都能进入；停在「关于」时再点当前
    /// 形态的按钮，回到该形态的默认页面。
    pub fn set_mode(&mut self, mode: ViewMode) {
        if self.mode == mode {
            if self.tab == Tab::About {
                self.tab = match mode {
                    ViewMode::Basic => Tab::Basic,
                    ViewMode::Monitor => self.last_monitor_tab,
                };
            }
            return;
        }
        if self.mode == ViewMode::Monitor && self.tab != Tab::About {
            self.last_monitor_tab = self.tab;
        }
        self.mode = mode;
        self.tab = match mode {
            ViewMode::Basic => Tab::Basic,
            ViewMode::Monitor => {
                // 切回来时立刻采一次，避免看到陈旧的曲线。
                self.force_refresh = true;
                self.last_monitor_tab
            }
        };
        save_mode(mode);
    }

    /// 申请读取 SMBIOS 表的权限，或重新读取一次。
    ///
    /// 两种情况共用：没有数据时是「授权读取」，已有数据时是「重新读取」——
    /// 每次都真去读固件、覆盖旧缓存，所以换过内存条后点一下就能刷新。
    /// 授权框会阻塞到用户操作完，因此放到后台线程；结果到了再重新采集一次明细。
    /// 用户取消不算错误，旧数据保持不动。
    /// 只在 Linux 的「内存插槽」卡片里调用；其他平台没有授权入口。
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    pub fn request_memory_permission(&mut self) {
        if self.memory_elevating {
            return;
        }
        self.memory_elevating = true;
        self.memory_error = None;
        let (tx, rx) = std::sync::mpsc::channel();
        self.memory_rx = Some(rx);
        std::thread::spawn(move || {
            #[cfg(target_os = "linux")]
            let result = crate::linux::request_smbios();
            #[cfg(not(target_os = "linux"))]
            let result: Result<Vec<u8>, String> = Err("当前平台无需授权".to_string());
            let _ = tx.send(result);
        });
    }

    /// 取回授权结果：成功后重新采一次整机明细，内存条随之出现。
    fn poll_memory_permission(&mut self) {
        let Some(rx) = self.memory_rx.take() else {
            return;
        };
        match rx.try_recv() {
            Ok(Ok(_)) => {
                self.memory_elevating = false;
                self.memory_error = None;
                self.memory_notice = Some("内存条信息已重新读取".to_string());
                self.summary_rx = crate::summary::spawn();
                self.summary_loading = self.summary_rx.is_some();
            }
            Ok(Err(message)) => {
                self.memory_elevating = false;
                self.memory_error = Some(message);
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                self.memory_rx = Some(rx);
            }
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                self.memory_elevating = false;
                self.memory_error = Some("授权进程异常退出".to_string());
            }
        }
    }

    /// 后台采集完成后取回结果；通道断开说明采集失败，不再等待。
    /// 取回后台线程送来的显卡快照。通道一直留着，每帧试读一次（空时立即返回）。
    fn poll_gpus(&mut self) {
        let Some(rx) = &self.gpus_rx else {
            return;
        };
        match rx.try_recv() {
            Ok(gpus) => self.gpus = gpus,
            Err(std::sync::mpsc::TryRecvError::Empty) => {}
            // 后台线程退出（创建失败或界面已关），不再轮询。
            Err(std::sync::mpsc::TryRecvError::Disconnected) => self.gpus_rx = None,
        }
    }

    fn poll_summary(&mut self) {
        let Some(rx) = self.summary_rx.take() else {
            return;
        };
        match rx.try_recv() {
            Ok(summary) => {
                // Windows 没有 DMI 目录，用 WMI 读到的固件信息补上。
                if self.dmi.is_none() {
                    self.dmi = summary.to_dmi();
                }
                self.summary = Some(summary);
                self.summary_loading = false;
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                self.summary_rx = Some(rx);
            }
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                self.summary_loading = false;
            }
        }
    }

    fn refresh(&mut self, now: Instant) {
        let dt = now
            .duration_since(self.last_tick)
            .as_secs_f64()
            .clamp(0.2, 60.0);
        self.last_tick = now;
        self.last_dt = dt;

        self.sys.refresh_cpu_usage();
        self.sys.refresh_memory();

        if let Some(networks) = &mut self.networks {
            networks.refresh(true);
        }
        if let Some(disks) = &mut self.disks {
            disks.refresh(false);
        }
        // 显卡由后台线程每 5 秒刷新一次，这里只更新随进程变化的静态信息。
        if now.duration_since(self.last_static) >= Duration::from_secs(5) {
            self.last_static = now;
            self.info = StaticInfo::collect(&self.sys);
        }

        self.uptime = System::uptime().unwrap_or(self.uptime);
        self.load = read_load();

        let cpu = self.sys.global_cpu_usage();
        // 启动时没有为 CPU 基线等待，历史里的 0 是占位；第一个真实值到了
        // 再铺满整条曲线，免得前半段是一段假的 0。
        if !self.history_seeded {
            self.history_seeded = true;
            for value in &mut self.cpu_history {
                *value = cpu;
            }
        }
        push_history(&mut self.cpu_history, cpu);
        push_history(&mut self.mem_history, memory_fraction(&self.sys));

        let (mut rx, mut tx) = (0u64, 0u64);
        if let Some(networks) = &self.networks {
            for (_, data) in networks {
                rx += data.received();
                tx += data.transmitted();
            }
        }
        if self.primed {
            self.rx_rate = rx as f64 / dt;
            self.tx_rate = tx as f64 / dt;
            push_history(&mut self.rx_history, self.rx_rate as f32);
            push_history(&mut self.tx_history, self.tx_rate as f32);
        } else {
            // 第一次采样包含服务启动以来的流量，丢弃以免出现尖峰。
            self.primed = true;
        }
    }

    // ---- 供页面读取的派生数据 ----

    pub fn cpu_usage(&self) -> f32 {
        self.sys.global_cpu_usage()
    }

    pub fn mem_total(&self) -> u64 {
        self.sys.total_memory()
    }

    pub fn mem_used(&self) -> u64 {
        self.sys.used_memory()
    }

    pub fn mem_available(&self) -> u64 {
        self.sys.available_memory()
    }

    pub fn swap_total(&self) -> u64 {
        self.sys.total_swap()
    }

    pub fn swap_used(&self) -> u64 {
        self.sys.used_swap()
    }

    /// (总容量, 可用容量)，按设备去重后汇总。
    pub fn disk_totals(&self) -> (u64, u64) {
        let mut total = 0;
        let mut available = 0;
        for disk in self.disks() {
            total += disk.total_space();
            available += disk.available_space();
        }
        (total, available)
    }

    /// 需要展示的磁盘：跳过容量为 0 的伪文件系统，并按设备去重。
    pub fn disks(&self) -> Vec<&sysinfo::Disk> {
        let Some(disks) = &self.disks else {
            return Vec::new();
        };
        let mut seen = std::collections::HashSet::new();
        let mut rows: Vec<&sysinfo::Disk> = disks
            .into_iter()
            .filter(|d| d.total_space() > 0)
            .filter(|d| {
                let key = (d.name().to_string_lossy().to_string(), d.total_space());
                seen.insert(key)
            })
            .collect();
        rows.sort_by(|a, b| b.total_space().cmp(&a.total_space()));
        rows
    }

    /// (累计接收, 累计发送)。
    pub fn net_totals(&self) -> (u64, u64) {
        let mut rx = 0;
        let mut tx = 0;
        if let Some(networks) = &self.networks {
            for (_, data) in networks {
                rx += data.total_received();
                tx += data.total_transmitted();
            }
        }
        (rx, tx)
    }

    pub fn networks(&self) -> Vec<(&std::ffi::OsString, &sysinfo::NetworkData)> {
        let Some(networks) = &self.networks else {
            return Vec::new();
        };
        let mut rows: Vec<_> = networks.into_iter().collect();
        rows.sort_by(|a, b| {
            let load_a = a.1.total_received() + a.1.total_transmitted();
            let load_b = b.1.total_received() + b.1.total_transmitted();
            load_b.cmp(&load_a)
        });
        rows
    }

    pub fn logical_cores(&self) -> usize {
        self.sys.cpus().len()
    }

    pub fn frequency_mhz(&self) -> u64 {
        self.sys.cpus().first().map(|c| c.frequency()).unwrap_or(0)
    }
}

impl App for HwApp {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        self.start_ticker(ui);
        self.poll_summary();
        self.poll_gpus();
        self.poll_memory_permission();

        let due = self.last_tick.elapsed() >= Duration::from_secs(self.interval as u64);
        // 基本信息模式只看静态数据，不必周期采样。
        if self.mode == ViewMode::Monitor && (self.force_refresh || (due && !self.paused)) {
            self.force_refresh = false;
            self.refresh(Instant::now());
        }

        pages::draw(self, ui);
    }
}

/// 显卡的界面快照。
///
/// `sysinfo::Gpus` 内部持有 dlopen 的 NVML / Vulkan 句柄（`*mut c_void`），
/// 不是 `Send`，不能直接跨线程传，所以后台线程只把界面要用的字段送回来。
pub struct GpuSnapshot {
    pub vendor: String,
    pub model: String,
    pub total_memory: Option<u64>,
    pub used_memory: Option<u64>,
    pub usage: Option<f32>,
    pub pci: String,
}

/// 后台枚举并周期刷新显卡。
///
/// 首次创建要 dlopen NVML 与枚举 Vulkan 设备，本机约 260ms——放在窗口出现
/// 之前就是那段时间的转圈。放进独立线程后，界面先用空列表渲染，每秒轮询一次
/// 通道，数据到了再显示；顺带把每 5 秒一次的刷新也从界面线程挪走。
fn spawn_gpu_watcher() -> Option<std::sync::mpsc::Receiver<Vec<GpuSnapshot>>> {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let Ok(mut gpus) = Gpus::new_with_refreshed_list() else {
            return;
        };
        loop {
            let snapshot = gpus
                .iter()
                .map(|gpu| GpuSnapshot {
                    vendor: gpu.vendor().unwrap_or("未知厂商").to_string(),
                    model: gpu.model().unwrap_or("未知型号").to_string(),
                    total_memory: gpu.total_memory(),
                    used_memory: gpu.used_memory(),
                    usage: gpu.usage(),
                    pci: gpu.pci().to_string(),
                })
                .collect();
            // 界面关掉后接收端消失，线程随即退出。
            if tx.send(snapshot).is_err() {
                return;
            }
            std::thread::sleep(Duration::from_secs(5));
            gpus.refresh(true);
        }
    });
    Some(rx)
}

fn read_load() -> Option<(f64, f64, f64)> {
    System::load_average()
        .ok()
        .map(|l| (l.one, l.five, l.fifteen))
}

fn memory_fraction(sys: &System) -> f32 {
    let total = sys.total_memory();
    if total == 0 {
        0.0
    } else {
        (sys.used_memory() as f64 / total as f64 * 100.0) as f32
    }
}

fn push_history(history: &mut VecDeque<f32>, value: f32) {
    if history.len() == HISTORY {
        history.pop_front();
    }
    history.push_back(value.max(0.0));
}

/// 用户上次选择的界面形态，按平台放在各自的配置目录里：
/// Windows `%APPDATA%\hw-info\ui.txt`、macOS `~/Library/Application Support`、
/// Linux `$XDG_CONFIG_HOME` 或 `~/.config`。
fn settings_path() -> Option<std::path::PathBuf> {
    #[cfg(windows)]
    {
        let base = std::env::var_os("APPDATA")?;
        return Some(
            std::path::PathBuf::from(base)
                .join("hw-info")
                .join("ui.txt"),
        );
    }
    #[cfg(target_os = "macos")]
    {
        let home = std::env::var_os("HOME")?;
        return Some(
            std::path::PathBuf::from(home)
                .join("Library")
                .join("Application Support")
                .join("hw-info")
                .join("ui.txt"),
        );
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        if let Some(base) = std::env::var_os("XDG_CONFIG_HOME") {
            if !base.is_empty() {
                return Some(
                    std::path::PathBuf::from(base)
                        .join("hw-info")
                        .join("ui.txt"),
                );
            }
        }
        let home = std::env::var_os("HOME")?;
        return Some(
            std::path::PathBuf::from(home)
                .join(".config")
                .join("hw-info")
                .join("ui.txt"),
        );
    }
    #[cfg(not(any(windows, unix)))]
    {
        None
    }
}

fn load_mode() -> ViewMode {
    settings_path()
        .and_then(|path| std::fs::read_to_string(path).ok())
        .map(|text| {
            if text.trim() == "monitor" {
                ViewMode::Monitor
            } else {
                ViewMode::Basic
            }
        })
        .unwrap_or(ViewMode::Basic)
}

fn save_mode(mode: ViewMode) {
    let Some(path) = settings_path() else {
        return;
    };
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let text = match mode {
        ViewMode::Basic => "basic",
        ViewMode::Monitor => "monitor",
    };
    let _ = std::fs::write(path, text);
}
