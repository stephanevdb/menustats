//! Samples system stats once per tick and keeps a short history for the sparklines.

use crate::netinfo::{self, NetInfo};
use crate::pdh::Pdh;
use crate::system::{self, Container, GpuInfo, Port};
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use sysinfo::{Components, CpuRefreshKind, Disks, MemoryRefreshKind, Networks, ProcessRefreshKind, ProcessesToUpdate, RefreshKind, System, UpdateKind};

#[derive(Clone, Default)]
pub struct Interface {
    pub name: String,
    pub down: f64,
    pub up: f64,
}

#[derive(Clone, Default)]
pub struct Disk {
    pub mount: String,
    pub label: String,
    pub total: u64,
    pub free: u64,
}

impl Disk {
    pub fn used(&self) -> u64 {
        self.total.saturating_sub(self.free)
    }

    pub fn fraction(&self) -> f32 {
        if self.total == 0 {
            0.0
        } else {
            self.used() as f32 / self.total as f32
        }
    }
}

#[derive(Clone, Default)]
pub struct Process {
    pub pid: u32,
    pub name: String,
    pub exe: String,
    /// Share of the whole machine, 0..1.
    pub cpu: f32,
    pub memory: u64,
    pub disk_read: f64,
    pub disk_write: f64,
    pub gpu: f32,
    pub has_window: bool,
}

/// Processes grouped by executable name, so every Chrome or Edge helper counts as one app.
#[derive(Clone, Default)]
pub struct ProcessGroup {
    pub name: String,
    pub exe: String,
    pub pids: Vec<u32>,
    pub cpu: f32,
    pub memory: u64,
    pub disk_read: f64,
    pub disk_write: f64,
    pub gpu: f32,
    pub has_window: bool,
}

/// A 2-minute series at the sample rate.
#[derive(Clone, Default)]
pub struct History {
    pub cpu: VecDeque<f32>,
    pub memory: VecDeque<f32>,
    pub gpu: VecDeque<f32>,
    pub net_down: VecDeque<f32>,
    pub net_up: VecDeque<f32>,
    pub disk_read: VecDeque<f32>,
    pub disk_write: VecDeque<f32>,
    pub capacity: usize,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Pressure {
    Normal,
    Elevated,
    Critical,
}

impl Pressure {
    pub fn title(self) -> &'static str {
        match self {
            Pressure::Normal => "Normal",
            Pressure::Elevated => "Elevated",
            Pressure::Critical => "Critical",
        }
    }
}

#[derive(Clone, Default)]
pub struct Snapshot {
    pub cpu: f32,
    pub cpu_user: f32,
    pub cpu_system: f32,
    pub cores: Vec<f32>,
    pub cpu_name: String,
    pub cpu_ghz: f32,
    pub process_count: u32,
    pub thread_count: u32,
    pub gpu: Option<f32>,
    pub gpu_info: Option<GpuInfo>,
    pub gpu_dedicated: u64,
    pub gpu_shared: u64,
    pub mem_total: u64,
    pub mem_used: u64,
    pub mem_modified: u64,
    pub mem_kernel: u64,
    pub mem_standby: u64,
    pub committed: u64,
    pub commit_limit: u64,
    pub swap_used: u64,
    pub net_down: f64,
    pub net_up: f64,
    pub interfaces: Vec<Interface>,
    pub net: NetInfo,
    pub disks: Vec<Disk>,
    pub disk_read: f64,
    pub disk_write: f64,
    pub temperatures: Vec<(String, f32)>,
    pub uptime: u64,
    pub processes: Vec<Process>,
    pub ports: Vec<Port>,
    /// None: not checked yet. Some(None): Docker isn't running.
    pub docker: Option<Option<Vec<Container>>>,
    pub history: History,
}

impl Snapshot {
    pub fn mem_fraction(&self) -> f32 {
        if self.mem_total == 0 {
            0.0
        } else {
            self.mem_used as f32 / self.mem_total as f32
        }
    }

    pub fn pressure(&self) -> Pressure {
        let commit = if self.commit_limit > 0 { self.committed as f32 / self.commit_limit as f32 } else { 0.0 };
        let f = self.mem_fraction();
        if f >= 0.95 || commit >= 0.95 {
            Pressure::Critical
        } else if f >= 0.85 || commit >= 0.85 {
            Pressure::Elevated
        } else {
            Pressure::Normal
        }
    }

    /// The Windows drive (usually C:), which the disk card, label and low-space alert follow.
    pub fn system_disk(&self) -> Option<&Disk> {
        let drive = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into()).to_ascii_uppercase();
        self.disks
            .iter()
            .find(|d| d.mount.to_ascii_uppercase().starts_with(&drive))
            .or_else(|| self.disks.first())
    }

    pub fn cpu_temperature(&self) -> Option<f32> {
        let cpu: Vec<f32> = self
            .temperatures
            .iter()
            .filter(|(l, _)| {
                let l = l.to_lowercase();
                l.contains("cpu") || l.contains("package") || l.contains("core") || l.contains("thermal")
            })
            .map(|(_, t)| *t)
            .collect();
        if cpu.is_empty() {
            self.temperatures.first().map(|(_, t)| *t)
        } else {
            Some(cpu.iter().sum::<f32>() / cpu.len() as f32)
        }
    }

    /// Processes grouped by app name.
    pub fn groups(&self) -> Vec<ProcessGroup> {
        let mut groups: HashMap<String, ProcessGroup> = HashMap::new();
        for p in &self.processes {
            let g = groups.entry(p.name.to_lowercase()).or_insert_with(|| ProcessGroup {
                name: p.name.clone(),
                exe: p.exe.clone(),
                ..Default::default()
            });
            g.pids.push(p.pid);
            g.cpu += p.cpu;
            g.memory += p.memory;
            g.disk_read += p.disk_read;
            g.disk_write += p.disk_write;
            g.gpu = (g.gpu + p.gpu).min(1.0);
            g.has_window |= p.has_window;
            if g.exe.is_empty() {
                g.exe = p.exe.clone();
            }
        }
        groups.into_values().collect()
    }
}

/// Results of slow lookups, filled in by worker threads.
#[derive(Default)]
struct Background {
    net: Mutex<NetInfo>,
    docker: Mutex<Option<Option<Vec<Container>>>>,
    net_busy: AtomicBool,
    docker_busy: AtomicBool,
}

pub struct Monitor {
    sys: System,
    networks: Networks,
    disks: Disks,
    components: Components,
    pdh: Option<Pdh>,
    gpu_info: Option<GpuInfo>,
    last: Instant,
    ticks: u64,
    history: History,
    processes_primed: bool,
    background: Arc<Background>,
    net_checked: Option<Instant>,
    public_checked: Option<Instant>,
    docker_checked: Option<Instant>,
}

impl Monitor {
    pub fn new() -> Self {
        let sys = System::new_with_specifics(
            RefreshKind::nothing()
                .with_cpu(CpuRefreshKind::everything())
                .with_memory(MemoryRefreshKind::everything()),
        );
        Self {
            sys,
            networks: Networks::new_with_refreshed_list(),
            disks: Disks::new_with_refreshed_list(),
            components: Components::new_with_refreshed_list(),
            pdh: Pdh::new(),
            gpu_info: system::gpu_info(),
            last: Instant::now(),
            ticks: 0,
            history: History::default(),
            processes_primed: false,
            background: Arc::new(Background::default()),
            net_checked: None,
            public_checked: None,
            docker_checked: None,
        }
    }

    /// `processes`: the Processes tab is open. `panel`: the panel is open at all.
    pub fn sample(&mut self, interval_secs: u64, processes: bool, panel: bool) -> Snapshot {
        let elapsed = self.last.elapsed().as_secs_f64().max(0.05);
        self.last = Instant::now();
        self.ticks += 1;

        self.sys.refresh_cpu_all();
        self.sys.refresh_memory();
        self.networks.refresh(true);
        // Volumes and sensors change rarely; refreshing them every ~10 s is plenty.
        if self.ticks % (10 / interval_secs).max(1) == 1 {
            self.disks.refresh(true);
            self.components.refresh(true);
        }

        let mut s = Snapshot {
            cpu: self.sys.global_cpu_usage() / 100.0,
            cores: self.sys.cpus().iter().map(|c| c.cpu_usage() / 100.0).collect(),
            cpu_name: self.sys.cpus().first().map(|c| c.brand().trim().to_string()).unwrap_or_default(),
            mem_total: self.sys.total_memory(),
            mem_used: self.sys.used_memory(),
            swap_used: self.sys.used_swap(),
            uptime: System::uptime(),
            gpu_info: self.gpu_info.clone(),
            ..Default::default()
        };
        let base_mhz = self.sys.cpus().iter().map(|c| c.frequency()).max().unwrap_or(0) as f32;

        let mut gpu_by_pid = HashMap::new();
        if let Some(pdh) = self.pdh.as_mut() {
            let p = pdh.sample();
            s.cpu_user = (p.get("user") / 100.0).clamp(0.0, 1.0) as f32;
            s.cpu_system = (p.get("system") / 100.0).clamp(0.0, 1.0) as f32;
            let performance = p.get("performance") as f32;
            s.cpu_ghz = if performance > 0.0 { base_mhz * performance / 100.0 / 1000.0 } else { base_mhz / 1000.0 };
            s.process_count = p.get("processes") as u32;
            s.thread_count = p.get("threads") as u32;
            s.disk_read = p.get("disk_read");
            s.disk_write = p.get("disk_write");
            s.mem_modified = p.get("modified") as u64;
            s.mem_standby = (p.get("standby_normal") + p.get("standby_reserve") + p.get("standby_core")) as u64;
            s.mem_kernel = p.get("nonpaged") as u64;
            s.committed = p.get("committed") as u64;
            s.commit_limit = p.get("commit_limit") as u64;
            s.gpu = p.gpu;
            s.gpu_dedicated = p.gpu_dedicated;
            s.gpu_shared = p.gpu_shared;
            gpu_by_pid = p.gpu_by_pid;
        }

        for (name, data) in self.networks.iter() {
            if name.contains("Loopback") || data.total_received() + data.total_transmitted() == 0 {
                continue;
            }
            let iface = Interface {
                name: name.clone(),
                down: data.received() as f64 / elapsed,
                up: data.transmitted() as f64 / elapsed,
            };
            s.net_down += iface.down;
            s.net_up += iface.up;
            s.interfaces.push(iface);
        }

        s.disks = self
            .disks
            .iter()
            .filter(|d| d.total_space() > 0)
            .map(|d| Disk {
                mount: d.mount_point().to_string_lossy().trim_end_matches('\\').to_string(),
                label: d.name().to_string_lossy().to_string(),
                total: d.total_space(),
                free: d.available_space(),
            })
            .collect();
        s.disks.sort_by(|a, b| a.mount.cmp(&b.mount));

        s.temperatures = self
            .components
            .iter()
            .filter_map(|c| c.temperature().filter(|t| *t > 0.0 && *t < 150.0).map(|t| (c.label().to_string(), t)))
            .collect();

        if processes {
            self.sample_processes(&mut s, elapsed, &gpu_by_pid);
            s.ports = system::listening_ports();
            self.refresh_docker();
        } else {
            self.processes_primed = false;
        }
        if panel {
            self.refresh_network();
        }
        s.net = self.background.net.lock().unwrap().clone();
        s.docker = self.background.docker.lock().unwrap().clone();

        self.push_history(&s, interval_secs);
        s.history = self.history.clone();
        s
    }

    fn sample_processes(&mut self, s: &mut Snapshot, elapsed: f64, gpu_by_pid: &HashMap<u32, f32>) {
        self.sys.refresh_processes_specifics(
            ProcessesToUpdate::All,
            true,
            ProcessRefreshKind::nothing().with_cpu().with_memory().with_disk_usage().with_exe(UpdateKind::OnlyIfNotSet),
        );
        let cores = self.sys.cpus().len().max(1) as f32;
        let windows = system::pids_with_windows();
        let me = std::process::id();
        for (pid, process) in self.sys.processes() {
            let pid = pid.as_u32();
            if pid == 0 {
                continue; // System Idle Process
            }
            let raw = process.name().to_string_lossy();
            let name = raw.strip_suffix(".exe").unwrap_or(&raw).to_string();
            let disk = process.disk_usage();
            s.processes.push(Process {
                pid,
                name: if pid == me { "MenuStats".into() } else { name },
                exe: process.exe().map(|p| p.to_string_lossy().to_string()).unwrap_or_default(),
                // CPU needs two samples; the first after opening the tab would be bogus.
                cpu: if self.processes_primed { process.cpu_usage() / 100.0 / cores } else { 0.0 },
                memory: process.memory(),
                disk_read: disk.read_bytes as f64 / elapsed,
                disk_write: disk.written_bytes as f64 / elapsed,
                gpu: gpu_by_pid.get(&pid).copied().unwrap_or(0.0),
                has_window: windows.contains(&pid),
            });
        }
        self.processes_primed = true;
    }

    fn refresh_network(&mut self) {
        let due = self.net_checked.is_none_or(|t| t.elapsed() > Duration::from_secs(10));
        if !due || self.background.net_busy.swap(true, Ordering::AcqRel) {
            return;
        }
        self.net_checked = Some(Instant::now());
        let refresh_public = self.public_checked.is_none_or(|t| t.elapsed() > Duration::from_secs(300));
        if refresh_public {
            self.public_checked = Some(Instant::now());
        }
        let background = self.background.clone();
        std::thread::spawn(move || {
            let previous = background.net.lock().unwrap().clone();
            let info = netinfo::collect(&previous, refresh_public);
            *background.net.lock().unwrap() = info;
            background.net_busy.store(false, Ordering::Release);
        });
    }

    fn refresh_docker(&mut self) {
        let due = self.docker_checked.is_none_or(|t| t.elapsed() > Duration::from_secs(5));
        if !due || self.background.docker_busy.swap(true, Ordering::AcqRel) {
            return;
        }
        self.docker_checked = Some(Instant::now());
        let background = self.background.clone();
        std::thread::spawn(move || {
            let containers = system::docker_containers();
            *background.docker.lock().unwrap() = Some(containers);
            background.docker_busy.store(false, Ordering::Release);
        });
    }

    fn push_history(&mut self, s: &Snapshot, interval_secs: u64) {
        let length = (120 / interval_secs.max(1)) as usize;
        self.history.capacity = length;
        let push = |series: &mut VecDeque<f32>, value: f32| {
            series.push_back(value);
            while series.len() > length {
                series.pop_front();
            }
        };
        push(&mut self.history.cpu, s.cpu);
        push(&mut self.history.memory, s.mem_fraction());
        push(&mut self.history.gpu, s.gpu.unwrap_or(0.0));
        push(&mut self.history.net_down, s.net_down as f32);
        push(&mut self.history.net_up, s.net_up as f32);
        push(&mut self.history.disk_read, s.disk_read as f32);
        push(&mut self.history.disk_write, s.disk_write as f32);
    }
}
