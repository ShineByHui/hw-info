//! 应用状态：硬件数据采集、刷新节奏与页面路由。

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use cpui::{App, IconName, Ui};
use sysinfo::{Disks, Gpus, Networks, System};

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
}

impl Tab {
    pub const ALL: [Tab; 8] = [
        Tab::Overview,
        Tab::Basic,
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
    pub sys: System,
    pub disks: Option<Disks>,
    pub networks: Option<Networks>,
    pub gpus: Option<Gpus>,
    pub info: StaticInfo,
    /// 主板与固件的型号信息（仅部分平台可读取）。
    pub dmi: Option<crate::dmi::DmiInfo>,
    /// 整机型号级明细（Windows 下由 WMI 提供）。
    pub summary: Option<crate::summary::Summary>,
    /// 整机明细是否仍在后台采集中。
    pub summary_loading: bool,
    summary_rx: Option<std::sync::mpsc::Receiver<crate::summary::Summary>>,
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
    last_gpu: Instant,
    primed: bool,
    ticker_started: bool,
}

impl HwApp {
    pub fn new() -> Self {
        // CPU 使用率来自两次采样之差，启动时先取一次基线。
        let mut sys = System::new_all().expect("无法读取系统信息");
        std::thread::sleep(sysinfo::MINIMUM_CPU_UPDATE_INTERVAL);
        sys.refresh_cpu_usage();
        sys.refresh_memory();

        let disks = Disks::new_with_refreshed_list().ok();
        let networks = Networks::new_with_refreshed_list().ok();
        let gpus = Gpus::new_with_refreshed_list().ok();
        let info = StaticInfo::collect(&sys);
        let dmi = crate::dmi::read();
        // 整机明细要走一轮 WMI 查询，放到后台线程，先渲染界面。
        let summary_rx = crate::summary::spawn();
        let summary_loading = summary_rx.is_some();

        let cpu = sys.global_cpu_usage();
        // 用基线值填满历史，让曲线从启动那一刻起就铺满整个宽度。
        let mut cpu_history = VecDeque::from(vec![0.0f32; HISTORY]);
        if let Some(last) = cpu_history.back_mut() {
            *last = cpu;
        }
        let mut mem_history = VecDeque::from(vec![0.0f32; HISTORY]);
        if let Some(last) = mem_history.back_mut() {
            *last = memory_fraction(&sys);
        }

        // 允许通过环境变量直接打开某个页面，便于截图与演示。
        let tab = std::env::var("HW_INFO_TAB")
            .ok()
            .and_then(|v| v.parse::<usize>().ok())
            .and_then(|i| Tab::ALL.get(i).copied())
            .unwrap_or(Tab::Overview);

        HwApp {
            tab,
            sys,
            disks,
            networks,
            gpus,
            info,
            dmi,
            summary: None,
            summary_loading,
            summary_rx,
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
            last_gpu: Instant::now(),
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

    /// 后台采集完成后取回结果；通道断开说明采集失败，不再等待。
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

    fn refresh(&mut self, now: Instant) {        let dt = now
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
        if now.duration_since(self.last_gpu) >= Duration::from_secs(5) {
            self.last_gpu = now;
            if let Some(gpus) = &mut self.gpus {
                gpus.refresh(true);
            }
            self.info = StaticInfo::collect(&self.sys);
        }

        self.uptime = System::uptime().unwrap_or(self.uptime);
        self.load = read_load();

        push_history(&mut self.cpu_history, self.sys.global_cpu_usage());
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
        self.sys
            .cpus()
            .first()
            .map(|c| c.frequency())
            .unwrap_or(0)
    }
}

impl App for HwApp {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        self.start_ticker(ui);
        self.poll_summary();

        let due = self.last_tick.elapsed() >= Duration::from_secs(self.interval as u64);
        if self.force_refresh || (due && !self.paused) {
            self.force_refresh = false;
            self.refresh(Instant::now());
        }

        pages::draw(self, ui);
    }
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
