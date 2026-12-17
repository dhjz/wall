//! 每个显示器一个壁纸窗口：tao 建窗 → 挂到 WorkerW → wry 建 WebView → 铺满该屏幕。

use anyhow::{anyhow, Context, Result};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use tao::dpi::{PhysicalPosition, PhysicalSize};
use tao::event_loop::EventLoopWindowTarget;
use tao::monitor::MonitorHandle;
use tao::window::{Window, WindowBuilder};
use wry::WebViewBuilder;
#[cfg(windows)]
use wry::WebViewBuilderExtWindows;

use crate::config::Config;
use crate::desktop::{self, Rect};
use crate::protocol;
use crate::UserEvent;

/// 传给 WebView2 的启动参数。
///
/// `--disable-features` 会整体替换 wry 的默认值（默认值负责去掉迷你菜单和 SmartScreen），
/// 所以这里把默认项一并写上，少了会出现右键菜单之类的多余 UI。
///
/// `CalculateNativeWinOcclusion` 是关键：壁纸窗口长年待在 WorkerW 里、被各种窗口盖住，
/// Windows 的遮挡检测会让 Chromium 停止出帧，`requestAnimationFrame` 一次都不回调
/// （页面自身的 `document.hidden` 仍然是 false），表现就是"壁纸是张静止图片"。
///
/// `BackForwardCache` 也关掉：正常切换壁纸走的是重建 WebView（见
/// `App::switch_wallpaper`），但保留这项可以防止以后有人再加 `load_url` 时，
/// 旧页面整份留在 BFCache 里不释放。
pub(crate) const BROWSER_ARGS: &str = "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection,CalculateNativeWinOcclusion,BackForwardCache \
     --autoplay-policy=no-user-gesture-required \
     --disable-backgrounding-occluded-windows \
     --disable-renderer-backgrounding \
     --disable-background-timer-throttling";

/// 通用 HUD（时钟 / 日期 / CPU 内存），注入每个壁纸页面。
///
/// 编进 exe，不依赖 `assets/`：壁纸包不用自带 HUD，也不用为了换位置/配色
/// 复制一份样式。页面加载后自动显示，可用 `window.showTime(...)` 调整，
/// 或 `window.__WALL_HUD = false` 关掉（见文件顶部注释）。
const HUD_SCRIPT: &str = include_str!("inject/time.js");

pub struct WallpaperWindow {
    /// 必须持有：Window 被 drop 时窗口就没了。
    #[allow(dead_code)]
    pub window: Window,
    pub webview: wry::WebView,
    pub hwnd: isize,
    rect: Rect,
    /// 显示器设备名（如 `\\.\DISPLAY1`），用于全屏检测按屏匹配。
    monitor_name: String,
}

impl WallpaperWindow {
    pub fn new(
        target: &EventLoopWindowTarget<UserEvent>,
        cfg: &Config,
        monitor: &MonitorHandle,
        workerw: isize,
    ) -> Result<Self> {
        let pos = monitor.position();
        let size = monitor.size();
        let rect = Rect {
            x: pos.x,
            y: pos.y,
            w: size.width as i32,
            h: size.height as i32,
        };
        let monitor_name = monitor.name().unwrap_or_default();

        let window = WindowBuilder::new()
            .with_title("wall")
            .with_decorations(false)
            .with_resizable(false)
            .with_visible(false)
            .with_inner_size(PhysicalSize::new(size.width, size.height))
            .with_position(PhysicalPosition::new(pos.x, pos.y))
            .build(target)
            .context("创建壁纸窗口失败")?;

        let hwnd = window_hwnd(&window)?;
        desktop::attach(hwnd, workerw, rect);

        let webview = WebViewBuilder::new()
            .with_url(wallpaper_url(cfg))
            .with_custom_protocol("wall".into(), protocol::handle)
            // 穿透窗口永远拿不到用户手势，必须放开 autoplay，声音由配置里的 muted 控制。
            .with_autoplay(true)
            // 壁纸窗口挂在 WorkerW 下、长期被其它窗口覆盖，Chromium 的窗口遮挡检测
            // 会把页面判成"不可见"从而彻底停掉 requestAnimationFrame（页面自报 visible
            // 也没用）。这里关掉遮挡检测与后台节流，动画才会一直跑。
            .with_additional_browser_args(BROWSER_ARGS)
            .with_initialization_script(mute_script(cfg.muted))
            .with_initialization_script(HUD_SCRIPT)
            .with_background_color((0, 0, 0, 255))
            .build(&window)
            .context("创建 WebView 失败")?;

        log::info!(
            "壁纸窗口就绪: {}x{} @ ({}, {})",
            rect.w,
            rect.h,
            rect.x,
            rect.y
        );

        Ok(Self {
            window,
            webview,
            hwnd,
            rect,
            monitor_name,
        })
    }

    /// 守护：父窗口变了（explorer 重启后 WorkerW 重建）就重新挂载。
    pub fn ensure_attached(&mut self, workerw: isize) {
        if workerw == 0 || self.hwnd == 0 || desktop::is_window(self.hwnd) == 0 {
            return;
        }
        if desktop::current_parent(self.hwnd) != workerw {
            log::info!("壁纸窗口父级变化，重新挂载到 WorkerW");
            desktop::attach(self.hwnd, workerw, self.rect);
        }
    }

    /// 当前壁纸窗口是否就在这块显示器上（按设备名匹配，分辨率变化也不怕）。
    pub fn covers_monitor(&self, name: &str) -> bool {
        !self.monitor_name.is_empty() && self.monitor_name.eq_ignore_ascii_case(name)
    }

    /// 暂停/恢复：隐藏顶层窗口并告诉 WebView2 不可见，停止渲染但保留进程与内存。
    pub fn set_paused(&self, paused: bool) {
        let visible = !paused;
        desktop::show(self.hwnd, visible);
        if let Err(e) = self.webview.set_visible(visible) {
            log::debug!("设置 WebView 可见性失败: {e}");
        }
    }
}

pub fn wallpaper_url(cfg: &Config) -> String {
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    format!(
        "http://wall.localhost/wp/{}/index.html?t={stamp}",
        cfg.wallpaper
    )
}

fn window_hwnd(window: &Window) -> Result<isize> {
    let handle = window
        .window_handle()
        .map_err(|e| anyhow!("获取窗口句柄失败: {e}"))?;
    match handle.as_raw() {
        RawWindowHandle::Win32(h) => Ok(h.hwnd.get()),
        _ => Err(anyhow!("不是 Win32 窗口句柄")),
    }
}

fn mute_script(muted: bool) -> String {
    format!(
        r#"window.__WALL_MUTED = {muted};
(function () {{
  function apply() {{
    if (!window.__WALL_MUTED) return;
    document.querySelectorAll('video,audio').forEach(function (el) {{ el.muted = true; }});
  }}
  document.addEventListener('DOMContentLoaded', apply);
  document.addEventListener('play', apply, true);
  try {{
    new MutationObserver(apply).observe(document.documentElement, {{ childList: true, subtree: true }});
  }} catch (e) {{}}
}})();"#,
        muted = if muted { "true" } else { "false" }
    )
}
