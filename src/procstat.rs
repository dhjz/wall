//! 占用采样：`wall.exe` 自身 + 它的全部子孙进程（WebView2 的 browser/gpu/renderer），
//! 外加整机 CPU / 内存占用百分比。
//!
//! 与 `desktop.rs` 一致，这里手写 FFI，不引入 `windows` crate。
//! 口径：
//! - 本程序 CPU：子树 `kernel+user` 时间增量 / 墙钟增量 / 逻辑核心数（任务管理器口径）；
//! - 本程序内存：子树「私有工作集」（private working set）之和，也就是任务管理器
//!   「内存」那一列。之前用 `WorkingSetSize` 会把 WebView2 运行时共享的 DLL 页
//!   在每个子进程里各算一遍，总和虚高到 350MB 左右；
//! - 系统 CPU：`GetSystemTimes` 的 (kernel+user-idle) / (kernel+user) 增量，0~100%；
//! - 系统内存：`GlobalMemoryStatusEx` 的 `dwMemoryLoad`，即物理内存占用百分比。

#![allow(non_snake_case)]

use std::collections::{HashMap, VecDeque};
use std::ffi::c_void;
use std::time::Instant;

#[derive(Clone, Copy, Debug)]
pub struct Sample {
    pub cpu_percent: f32,
    pub mem_mb: u64,
    /// 整机 CPU 占用百分比（0~100，已按全部逻辑核心归一化）。
    pub sys_cpu_percent: f32,
    /// 整机物理内存占用百分比（0~100）。
    pub sys_mem_percent: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct FileTime {
    dwLowDateTime: u32,
    dwHighDateTime: u32,
}

impl FileTime {
    fn ticks(self) -> u64 {
        ((self.dwHighDateTime as u64) << 32) | self.dwLowDateTime as u64
    }
}

/// PROCESS_MEMORY_COUNTERS_EX2（x64 布局：两个 u32 之后按 8 字节对齐）。
///
/// 关键字段是 `PrivateWorkingSetSize`：任务管理器「内存」列就是它，
/// 既不含共享 DLL 页，也不含已提交但未驻留的部分。
#[repr(C)]
#[derive(Default)]
struct ProcessMemoryCountersEx2 {
    cb: u32,
    PageFaultCount: u32,
    PeakWorkingSetSize: usize,
    WorkingSetSize: usize,
    QuotaPeakPagedPoolUsage: usize,
    QuotaPagedPoolUsage: usize,
    QuotaPeakNonPagedPoolUsage: usize,
    QuotaNonPagedPoolUsage: usize,
    PagefileUsage: usize,
    PeakPagefileUsage: usize,
    PrivateUsage: usize,
    PrivateWorkingSetSize: usize,
    SharedCommitUsage: usize,
}

/// PROCESSENTRY32W。
#[repr(C)]
struct ProcessEntry32W {
    dwSize: u32,
    cntUsage: u32,
    th32ProcessID: u32,
    th32DefaultHeapID: usize,
    th32ModuleID: u32,
    cntThreads: u32,
    th32ParentProcessID: u32,
    pcPriClassBase: i32,
    dwFlags: u32,
    szExeFile: [u16; MAX_PATH],
}

/// MEMORYSTATUSEX（x64 布局：两个 u32 之后是 7 个 u64）。
#[repr(C)]
#[derive(Default)]
struct MemoryStatusEx {
    dwLength: u32,
    dwMemoryLoad: u32,
    ullTotalPhys: u64,
    ullAvailPhys: u64,
    ullTotalPageFile: u64,
    ullAvailPageFile: u64,
    ullTotalVirtual: u64,
    ullAvailVirtual: u64,
    ullAvailExtendedVirtual: u64,
}

const MAX_PATH: usize = 260;
const TH32CS_SNAPPROCESS: u32 = 0x0000_0002;
const INVALID_HANDLE_VALUE: isize = -1;
const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;

#[link(name = "kernel32")]
extern "system" {
    fn GetCurrentProcessId() -> u32;
    fn CreateToolhelp32Snapshot(dwFlags: u32, th32ProcessID: u32) -> isize;
    fn Process32FirstW(hSnapshot: isize, lppe: *mut ProcessEntry32W) -> i32;
    fn Process32NextW(hSnapshot: isize, lppe: *mut ProcessEntry32W) -> i32;
    fn CloseHandle(hObject: isize) -> i32;
    fn OpenProcess(dwDesiredAccess: u32, bInheritHandle: i32, dwProcessId: u32) -> isize;
    fn GetProcessTimes(
        hProcess: isize,
        lpCreationTime: *mut FileTime,
        lpExitTime: *mut FileTime,
        lpKernelTime: *mut FileTime,
        lpUserTime: *mut FileTime,
    ) -> i32;
    fn GetSystemTimes(
        lpIdleTime: *mut FileTime,
        lpKernelTime: *mut FileTime,
        lpUserTime: *mut FileTime,
    ) -> i32;
    fn GlobalMemoryStatusEx(lpBuffer: *mut MemoryStatusEx) -> i32;
}

#[link(name = "psapi")]
extern "system" {
    fn GetProcessMemoryInfo(hProcess: isize, ppsmemCounters: *mut c_void, cb: u32) -> i32;
}

/// 采样器：只在主线程 5s tick 里调用，内部只保留上一样本点。
pub struct Sampler {
    last_at: Instant,
    last_ticks: u64,
    /// 上一次整机时间（idle, kernel, user），kernel 里已包含 idle。
    last_sys: (u64, u64, u64),
    cores: f64,
    primed: bool,
    latest: Option<Sample>,
}

impl Sampler {
    pub fn new() -> Self {
        let cores = std::thread::available_parallelism()
            .map(|n| n.get() as f64)
            .unwrap_or(1.0)
            .max(1.0);
        Self {
            last_at: Instant::now(),
            last_ticks: 0,
            last_sys: (0, 0, 0),
            cores,
            primed: false,
            latest: None,
        }
    }

    /// 最近一次采样结果（页面重载后可直接补发，不必等下一个 5s）。
    pub fn latest(&self) -> Option<Sample> {
        self.latest
    }

    /// 重新采样。首次调用只记基线，返回 `None`。
    pub fn poll(&mut self) -> Option<Sample> {
        let now = Instant::now();
        let pids = subtree_pids();
        let (ticks, mem) = sum_usage(&pids);
        let sys = system_times();
        let prev_sys = self.last_sys;
        self.last_sys = sys;

        let dt = now.duration_since(self.last_at).as_secs_f64();
        let dticks = ticks.saturating_sub(self.last_ticks);
        self.last_at = now;
        self.last_ticks = ticks;

        if !self.primed {
            self.primed = true;
            return None;
        }
        if dt <= 0.05 {
            return self.latest;
        }

        // FILETIME 单位为 100ns。
        let cpu = (dticks as f64 / 1e7) / dt / self.cores * 100.0;
        let sample = Sample {
            cpu_percent: cpu.clamp(0.0, 100.0 * self.cores) as f32,
            mem_mb: (mem as u64) / (1024 * 1024),
            sys_cpu_percent: system_cpu_percent(prev_sys, sys),
            sys_mem_percent: system_mem_percent(),
        };
        self.latest = Some(sample);
        self.latest
    }
}

/// 整机累计时间（idle, kernel, user），失败时返回全 0。
fn system_times() -> (u64, u64, u64) {
    let mut idle = FileTime::default();
    let mut kernel = FileTime::default();
    let mut user = FileTime::default();
    // SAFETY: 三个输出指针都指向本函数栈上的 FileTime。
    let ok = unsafe { GetSystemTimes(&mut idle, &mut kernel, &mut user) };
    if ok == 0 {
        return (0, 0, 0);
    }
    (idle.ticks(), kernel.ticks(), user.ticks())
}

fn system_cpu_percent(prev: (u64, u64, u64), cur: (u64, u64, u64)) -> f32 {
    let idle = cur.0.saturating_sub(prev.0);
    // kernel 时间包含 idle。
    let total = cur.1.saturating_sub(prev.1) + cur.2.saturating_sub(prev.2);
    if total == 0 {
        return 0.0;
    }
    let busy = total.saturating_sub(idle);
    (busy as f64 / total as f64 * 100.0).clamp(0.0, 100.0) as f32
}

fn system_mem_percent() -> f32 {
    let mut status = MemoryStatusEx {
        dwLength: std::mem::size_of::<MemoryStatusEx>() as u32,
        ..Default::default()
    };
    // SAFETY: dwLength 已按结构体实际大小填好。
    let ok = unsafe { GlobalMemoryStatusEx(&mut status) };
    if ok == 0 {
        return 0.0;
    }
    status.dwMemoryLoad.min(100) as f32
}

/// 当前进程的整棵子树（含自身）。
fn subtree_pids() -> Vec<u32> {
    let mut children: HashMap<u32, Vec<u32>> = HashMap::new();
    let mut entry: ProcessEntry32W = unsafe { std::mem::zeroed() };
    entry.dwSize = std::mem::size_of::<ProcessEntry32W>() as u32;

    // SAFETY: 快照句柄在函数内关闭；PROCESSENTRY32W 由 Rust 布局，dwSize 已设置。
    let snap = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
    if snap == INVALID_HANDLE_VALUE || snap == 0 {
        return vec![unsafe { GetCurrentProcessId() }];
    }

    unsafe {
        let mut ok = Process32FirstW(snap, &mut entry) != 0;
        while ok {
            let pid = entry.th32ProcessID;
            let ppid = entry.th32ParentProcessID;
            if pid != 0 && pid != ppid {
                children.entry(ppid).or_default().push(pid);
            }
            ok = Process32NextW(snap, &mut entry) != 0;
        }
        CloseHandle(snap);
    }

    let root = unsafe { GetCurrentProcessId() };
    let mut out = Vec::new();
    let mut queue = VecDeque::new();
    out.push(root);
    queue.push_back(root);
    while let Some(pid) = queue.pop_front() {
        if let Some(kids) = children.get(&pid) {
            for &kid in kids {
                if !out.contains(&kid) {
                    out.push(kid);
                    queue.push_back(kid);
                }
            }
        }
    }
    out
}

/// 子树 CPU 累计时间（100ns）与私有工作集字节数。
fn sum_usage(pids: &[u32]) -> (u64, usize) {
    let mut ticks = 0u64;
    let mut mem = 0usize;
    for &pid in pids {
        // SAFETY: 句柄失败返回 0；成功时在块末关闭。
        unsafe {
            // 取时间只需要 LIMITED；内存计数器连 LIMITED 也够用。
            let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if handle == 0 {
                continue;
            }

            let mut created = FileTime::default();
            let mut exited = FileTime::default();
            let mut kernel = FileTime::default();
            let mut user = FileTime::default();
            if GetProcessTimes(handle, &mut created, &mut exited, &mut kernel, &mut user) != 0 {
                ticks += kernel.ticks() + user.ticks();
            }

            let mut counters = ProcessMemoryCountersEx2 {
                cb: std::mem::size_of::<ProcessMemoryCountersEx2>() as u32,
                ..Default::default()
            };
            let cb = counters.cb;
            let p = (&mut counters as *mut ProcessMemoryCountersEx2) as *mut c_void;
            if GetProcessMemoryInfo(handle, p, cb) != 0 {
                mem += if counters.PrivateWorkingSetSize > 0 {
                    counters.PrivateWorkingSetSize
                } else {
                    // 老系统不填 EX2 时退回总工作集，至少不是 0。
                    counters.WorkingSetSize
                };
            }

            CloseHandle(handle);
        }
    }
    (ticks, mem)
}
