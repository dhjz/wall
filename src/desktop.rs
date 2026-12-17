//! Win32 桌面层级操作：把窗口挂到桌面图标下层的 WorkerW。
//!
//! 这里刻意手写 FFI，不依赖 `windows` crate 的版本化 API，
//! 避免 crate 升级导致的签名飘移。

#![allow(non_snake_case)]

use std::ffi::c_void;
use std::ptr::null;

pub type Hwnd = isize;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

const GWL_STYLE: i32 = -16;
const GWL_EXSTYLE: i32 = -20;

const WS_CHILD: u32 = 0x4000_0000;
const WS_VISIBLE: u32 = 0x1000_0000;
const WS_POPUP: u32 = 0x8000_0000;
const WS_CAPTION: u32 = 0x00C0_0000;
const WS_THICKFRAME: u32 = 0x0004_0000;
const WS_SYSMENU: u32 = 0x0008_0000;
const WS_MINIMIZEBOX: u32 = 0x0002_0000;
const WS_MAXIMIZEBOX: u32 = 0x0001_0000;
const WS_BORDER: u32 = 0x0080_0000;
const WS_DLGFRAME: u32 = 0x0040_0000;
const WS_CLIPCHILDREN: u32 = 0x0200_0000;
const WS_CLIPSIBLINGS: u32 = 0x0400_0000;

const WS_EX_TRANSPARENT: u32 = 0x0000_0020;
const WS_EX_TOOLWINDOW: u32 = 0x0000_0080;
const WS_EX_NOACTIVATE: u32 = 0x0800_0000;
const WS_EX_APPWINDOW: u32 = 0x0004_0000;
const WS_EX_WINDOWEDGE: u32 = 0x0000_0100;
const WS_EX_CLIENTEDGE: u32 = 0x0000_0200;
const WS_EX_DLGMODALFRAME: u32 = 0x0000_0001;

const SWP_NOACTIVATE: u32 = 0x0010;
const SWP_FRAMECHANGED: u32 = 0x0020;
const SWP_SHOWWINDOW: u32 = 0x0040;
const SW_HIDE: i32 = 0;
const SW_SHOW: i32 = 5;
const SMTO_ABORTIFHUNG: u32 = 0x0002;
const HWND_BOTTOM: Hwnd = 1;
const ERROR_ALREADY_EXISTS: u32 = 183;
const MONITOR_DEFAULTTONEAREST: u32 = 2;

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct WinRect {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}

/// MONITORINFOEXW。
#[repr(C)]
struct MonitorInfoExW {
    cbSize: u32,
    rcMonitor: WinRect,
    rcWork: WinRect,
    dwFlags: u32,
    szDevice: [u16; 32],
}

#[link(name = "user32")]
extern "system" {
    fn FindWindowW(lpClassName: *const u16, lpWindowName: *const u16) -> Hwnd;
    fn FindWindowExW(
        hWndParent: Hwnd,
        hWndChildAfter: Hwnd,
        lpszClass: *const u16,
        lpszWindow: *const u16,
    ) -> Hwnd;
    fn EnumWindows(lpEnumFunc: Option<unsafe extern "system" fn(Hwnd, isize) -> i32>, lParam: isize)
        -> i32;
    fn SetParent(hWndChild: Hwnd, hWndNewParent: Hwnd) -> Hwnd;
    fn GetParent(hWnd: Hwnd) -> Hwnd;
    fn SetWindowLongPtrW(hWnd: Hwnd, nIndex: i32, dwNewLong: isize) -> isize;
    fn GetWindowLongPtrW(hWnd: Hwnd, nIndex: i32) -> isize;
    fn SetWindowPos(
        hWnd: Hwnd,
        hWndInsertAfter: Hwnd,
        X: i32,
        Y: i32,
        cx: i32,
        cy: i32,
        uFlags: u32,
    ) -> i32;
    fn ShowWindow(hWnd: Hwnd, nCmdShow: i32) -> i32;
    fn IsWindow(hWnd: Hwnd) -> i32;
    fn IsWindowVisible(hWnd: Hwnd) -> i32;
    fn IsIconic(hWnd: Hwnd) -> i32;
    fn GetForegroundWindow() -> Hwnd;
    fn GetWindowRect(hWnd: Hwnd, lpRect: *mut WinRect) -> i32;
    fn GetClassNameW(hWnd: Hwnd, lpClassName: *mut u16, nMaxCount: i32) -> i32;
    fn GetWindowThreadProcessId(hWnd: Hwnd, lpdwProcessId: *mut u32) -> u32;
    fn MonitorFromWindow(hWnd: Hwnd, dwFlags: u32) -> isize;
    fn GetMonitorInfoW(hMonitor: isize, lpmi: *mut MonitorInfoExW) -> i32;
    fn SendMessageTimeoutW(
        hWnd: Hwnd,
        Msg: u32,
        wParam: usize,
        lParam: isize,
        fuFlags: u32,
        uTimeout: u32,
        lpdwResult: *mut usize,
    ) -> isize;
    fn SetProcessDpiAwarenessContext(value: isize) -> i32;
    fn SetProcessDPIAware() -> i32;
    fn Sleep(dwMilliseconds: u32);
}

#[link(name = "kernel32")]
extern "system" {
    fn CreateMutexW(lpMutexAttributes: *const c_void, bInitialOwner: i32, lpName: *const u16) -> isize;
    fn GetLastError() -> u32;
    fn GetCurrentProcessId() -> u32;
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// 进程级 Per-Monitor-V2 DPI 感知，必须在建窗前调用。
pub fn set_dpi_awareness() {
    const DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2: isize = -4;
    unsafe {
        if SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) == 0 {
            let _ = SetProcessDPIAware();
        }
    }
}

/// 单实例：拿命名互斥体。重复启动返回 false。
///
/// 互斥体句柄故意泄漏，跟随进程生命周期释放。
pub fn single_instance() -> bool {
    unsafe {
        let name = wide("Local\\wall-portable-single");
        let handle = CreateMutexW(null(), 0, name.as_ptr());
        if handle == 0 {
            // 创建失败时不阻断启动，宁可多开也不要起不来。
            return true;
        }
        GetLastError() != ERROR_ALREADY_EXISTS
    }
}

struct EnumCtx {
    defview_parent: Hwnd,
}

unsafe extern "system" fn enum_proc(hwnd: Hwnd, lparam: isize) -> i32 {
    let ctx = &mut *(lparam as *mut EnumCtx);
    let shell_cls = wide("SHELLDLL_DefView");
    let defview = FindWindowExW(hwnd, 0, shell_cls.as_ptr(), null());
    if defview != 0 {
        ctx.defview_parent = hwnd;
    }
    1
}

/// 返回 (含 SHELLDLL_DefView 的顶层窗口, 它后面的 WorkerW)。
/// 第二个值非 0 才说明找到了真正的壁纸层；找不到 WorkerW 时只有图标层。
unsafe fn find_workerw_pair() -> (Hwnd, Hwnd) {
    let mut ctx = EnumCtx {
        defview_parent: 0,
    };
    EnumWindows(Some(enum_proc), &mut ctx as *mut EnumCtx as isize);

    let worker = if ctx.defview_parent != 0 {
        let worker_cls = wide("WorkerW");
        // 图标层本身也可能是一个 WorkerW（含 SHELLDLL_DefView），所以必须取它
        // 后面的下一个顶层 WorkerW，而不是第一个。
        FindWindowExW(0, ctx.defview_parent, worker_cls.as_ptr(), null())
    } else {
        0
    };
    (ctx.defview_parent, worker)
}

/// 经典 WorkerW 算法：
/// 1. 给 Progman 发 0x052C 触发桌面生成 WorkerW；
/// 2. 找到含 SHELLDLL_DefView 的顶层窗口；
/// 3. 取它之后的顶层 WorkerW 兄弟窗口（图标在 DefView 里，壁纸挂它下面）。
///
/// 0x052C 的参数很关键：`wParam = 0xD, lParam = 1` 才会让 Explorer 真正重建
/// WorkerW；只发 `lParam = 0`（或 0,0）在 Win10 22H2 上会返回成功但什么都不做，
/// 结果只能降级挂到 Progman——窗口看似“就绪”，实际上被桌面静态壁纸盖住看不见。
pub fn find_workerw() -> Hwnd {
    unsafe {
        // 已经存在就直接复用，避免每次 5s 巡检都去戳一次 Explorer。
        let (defview_parent, existing) = find_workerw_pair();
        if existing != 0 {
            return existing;
        }

        let progman_cls = wide("Progman");
        let progman = FindWindowW(progman_cls.as_ptr(), null());
        if progman != 0 {
            let mut result: usize = 0;
            SendMessageTimeoutW(progman, 0x052C, 0x0D, 1, SMTO_ABORTIFHUNG, 1000, &mut result);
            // WorkerW 是 Explorer 在处理消息时创建的，一般立刻就好；给异步实现
            // 留一点余量，短暂轮询几次。
            for _ in 0..8 {
                let (_, worker) = find_workerw_pair();
                if worker != 0 {
                    return worker;
                }
                Sleep(25);
            }
        }

        if defview_parent != 0 {
            // 降级：直接挂到含图标的窗口（用 HWND_BOTTOM 保证图标在上层）。
            return defview_parent;
        }
        if progman != 0 {
            log::warn!("未创建出真正的 WorkerW，降级挂到 Progman（壁纸可能被遮挡）");
            return progman;
        }
        0
    }
}

pub fn is_window(hwnd: Hwnd) -> i32 {
    unsafe { IsWindow(hwnd) }
}

pub fn current_parent(hwnd: Hwnd) -> Hwnd {
    unsafe { GetParent(hwnd) }
}

/// 把窗口改造成"桌面壁纸层"：无边框、子窗口、点击穿透、不激活、不进 Alt+Tab。
pub fn attach(hwnd: Hwnd, parent: Hwnd, rect: Rect) {
    if hwnd == 0 {
        return;
    }
    unsafe {
        let style = (GetWindowLongPtrW(hwnd, GWL_STYLE) & 0xFFFF_FFFF) as u32;
        let style = style
            & !(WS_POPUP
                | WS_CAPTION
                | WS_THICKFRAME
                | WS_SYSMENU
                | WS_MINIMIZEBOX
                | WS_MAXIMIZEBOX
                | WS_BORDER
                | WS_DLGFRAME);
        let style = style | WS_CHILD | WS_VISIBLE | WS_CLIPCHILDREN | WS_CLIPSIBLINGS;
        SetWindowLongPtrW(hwnd, GWL_STYLE, style as isize);

        let ex = (GetWindowLongPtrW(hwnd, GWL_EXSTYLE) & 0xFFFF_FFFF) as u32;
        let ex = ex & !(WS_EX_APPWINDOW | WS_EX_WINDOWEDGE | WS_EX_CLIENTEDGE | WS_EX_DLGMODALFRAME);
        // 刻意不加 WS_EX_LAYERED：分层窗口与 WebView2 子窗口合成容易黑屏，
        // 点击穿透由 WS_EX_TRANSPARENT 单独保证即可。
        let ex = ex | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT | WS_EX_TOOLWINDOW;
        SetWindowLongPtrW(hwnd, GWL_EXSTYLE, ex as isize);

        if parent != 0 {
            SetParent(hwnd, parent);
        }

        SetWindowPos(
            hwnd,
            HWND_BOTTOM,
            rect.x,
            rect.y,
            rect.w.max(1),
            rect.h.max(1),
            SWP_NOACTIVATE | SWP_FRAMECHANGED | SWP_SHOWWINDOW,
        );
        ShowWindow(hwnd, SW_SHOW);
    }
}

pub fn show(hwnd: Hwnd, visible: bool) {
    if hwnd == 0 {
        return;
    }
    unsafe {
        ShowWindow(hwnd, if visible { SW_SHOW } else { SW_HIDE });
    }
}

fn class_name(hwnd: Hwnd) -> String {
    let mut buf = [0u16; 128];
    // SAFETY: 缓冲区长度与传入的 nMaxCount 一致。
    let n = unsafe { GetClassNameW(hwnd, buf.as_mut_ptr(), buf.len() as i32) };
    if n <= 0 {
        return String::new();
    }
    String::from_utf16_lossy(&buf[..n as usize])
}

/// 当前前台窗口铺满它所在显示器时，返回该显示器的设备名（如 `\\.\DISPLAY1`）。
///
/// 只认铺满整个显示器的前台窗口；普通最大化窗口会留出任务栏，不算。
/// 桌面/任务栏和 wall 自己的窗口不算，避免误暂停。
pub fn fullscreen_monitor() -> Option<String> {
    // SAFETY: 所有 Win32 输出都写到本函数栈上的结构体/缓冲区；句柄只读不持有。
    unsafe {
        let fg = GetForegroundWindow();
        if fg == 0 || IsWindowVisible(fg) == 0 || IsIconic(fg) != 0 {
            return None;
        }

        let mut pid = 0u32;
        GetWindowThreadProcessId(fg, &mut pid);
        if pid != 0 && pid == GetCurrentProcessId() {
            return None;
        }

        let class = class_name(fg);
        if matches!(
            class.as_str(),
            "Progman" | "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd"
        ) {
            return None;
        }

        let hmon = MonitorFromWindow(fg, MONITOR_DEFAULTTONEAREST);
        if hmon == 0 {
            return None;
        }
        let mut info: MonitorInfoExW = std::mem::zeroed();
        info.cbSize = std::mem::size_of::<MonitorInfoExW>() as u32;
        if GetMonitorInfoW(hmon, &mut info) == 0 {
            return None;
        }

        let mut wr = WinRect::default();
        if GetWindowRect(fg, &mut wr) == 0 {
            return None;
        }
        let m = info.rcMonitor;
        if wr.left > m.left || wr.top > m.top || wr.right < m.right || wr.bottom < m.bottom {
            return None;
        }

        let end = info
            .szDevice
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(info.szDevice.len());
        if end == 0 {
            return None;
        }
        Some(String::from_utf16_lossy(&info.szDevice[..end]))
    }
}
