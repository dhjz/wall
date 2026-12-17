#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

//! wall —— Rust + WebView2 动态桌面壁纸。
//!
//! 架构：
//! - 主线程独占所有 HWND / WebView（tao 事件循环）；
//! - 每台显示器一个壁纸窗口，窗口被 SetParent 进 WorkerW，位于桌面图标下层；
//! - 壁纸窗口点击穿透，不抢焦点，不进 Alt+Tab；
//! - 托盘 + 设置窗口控制一切，配置写在 exe 同目录 config.json；
//! - 半守护：5s 巡检 WorkerW 并重挂，15s JS 心跳缺失则重建 WebView。

#[cfg(not(windows))]
compile_error!("wall 目前只支持 Windows（依赖 WorkerW 桌面窗口层级）。");

mod autostart;
mod config;
mod desktop;
mod procstat;
mod protocol;
mod settings_window;
mod tray;
mod wallpaper;

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde::Deserialize;
use serde_json::json;
use tao::event::{Event, StartCause, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy, EventLoopWindowTarget};
use tray_icon::TrayIconEvent;

use crate::config::{Config, DisplayScope};
use crate::procstat::Sampler;
use crate::settings_window::SettingsWindow;
use crate::wallpaper::WallpaperWindow;

pub enum UserEvent {
    /// 设置页通过 window.ipc.postMessage 发来的 JSON 字符串。
    Ipc(String),
    /// 托盘菜单项 id。
    ///
    /// muda/tray-icon 的菜单事件只是塞进自己的全局 channel，不会唤醒 tao 的
    /// `WaitUntil` 等待；不转发成 UserEvent 的话，点完菜单最多要等下一次 5s
    /// 巡检才会被处理。
    Menu(String),
}

#[derive(Debug, Deserialize)]
struct IpcMsg {
    cmd: String,
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    value: Option<serde_json::Value>,
}

fn main() {
    init_logging();
    log::info!(
        "wall {} 启动 · {}",
        env!("CARGO_PKG_VERSION"),
        config::exe_dir().display()
    );

    desktop::set_dpi_awareness();

    if !desktop::single_instance() {
        log::warn!("已有实例在运行，退出本次启动");
        return;
    }

    let cfg = Config::load_or_init();
    let event_loop = EventLoopBuilder::<UserEvent>::with_user_event().build();
    let proxy = event_loop.create_proxy();

    // tray-icon 官方也要求这样做：把菜单事件转发进事件循环，否则事件循环
    // 还停在 GetMessage/5s 定时器上，菜单点了没反应。
    let menu_proxy = proxy.clone();
    tray_icon::menu::MenuEvent::set_event_handler(Some(Arc::new(move |event| {
        let _ = menu_proxy.send_event(UserEvent::Menu(event.id().0.clone()));
    })));

    let mut app = App::new(cfg, proxy);

    event_loop.run(move |event, target, control_flow| {
        match event {
            Event::NewEvents(StartCause::Init) => app.boot(target),
            Event::NewEvents(StartCause::ResumeTimeReached { .. }) => app.on_timer(target),
            Event::NewEvents(_) => app.pump(),
            Event::UserEvent(UserEvent::Ipc(body)) => app.handle_ipc(body, target),
            Event::UserEvent(UserEvent::Menu(id)) => app.handle_menu(id, target, control_flow),
            Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                window_id,
                ..
            } => app.on_close(window_id),
            Event::LoopDestroyed => app.shutdown(),
            _ => {}
        }

        if !matches!(*control_flow, ControlFlow::Exit) {
            *control_flow = ControlFlow::WaitUntil(app.next_deadline());
        }
    });
}

fn init_logging() {
    let mut builder =
        env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info"));
    if let Ok(file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(config::log_path())
    {
        builder.target(env_logger::Target::Pipe(Box::new(file)));
    }
    let _ = builder.try_init();
}

struct App {
    cfg: Config,
    proxy: EventLoopProxy<UserEvent>,
    tray: Option<tray::Tray>,
    wallpapers: Vec<WallpaperWindow>,
    settings: Option<SettingsWindow>,
    workerw: isize,
    next_tick: Instant,
    /// 全屏检测的独立节拍（约 1s），不跟 5s 采样绑在一起。
    next_fs_check: Instant,
    /// 当前前台全屏窗口所在的显示器设备名。
    covered_monitor: Option<String>,
    /// 最近一次枚举到的显示器总数（设置页据此禁用“仅副屏”）。
    monitor_count: usize,
    ticks: u64,
    beat: Arc<AtomicU32>,
    beat_waiting: bool,
    stats: Sampler,
    layout: Vec<(i32, i32, u32, u32)>,
}

impl App {
    fn new(cfg: Config, proxy: EventLoopProxy<UserEvent>) -> Self {
        let now = Instant::now();
        Self {
            cfg,
            proxy,
            tray: None,
            wallpapers: Vec::new(),
            settings: None,
            workerw: 0,
            next_tick: now + Duration::from_secs(5),
            next_fs_check: now + Duration::from_millis(300),
            covered_monitor: None,
            monitor_count: 0,
            ticks: 0,
            beat: Arc::new(AtomicU32::new(0)),
            beat_waiting: false,
            stats: Sampler::new(),
            layout: Vec::new(),
        }
    }

    fn next_deadline(&self) -> Instant {
        std::cmp::min(self.next_tick, self.next_fs_check)
    }

    fn on_timer(&mut self, target: &EventLoopWindowTarget<UserEvent>) {
        let now = Instant::now();
        if now >= self.next_fs_check {
            self.check_fullscreen();
            self.next_fs_check = Instant::now() + Duration::from_millis(1000);
        }
        if now >= self.next_tick {
            self.tick(target);
        }
    }

    fn boot(&mut self, target: &EventLoopWindowTarget<UserEvent>) {
        self.workerw = desktop::find_workerw();
        if self.workerw == 0 {
            log::error!("未找到 WorkerW / Progman，壁纸可能无法贴到桌面");
        } else {
            log::info!("WorkerW = {:#x}", self.workerw);
        }

        if self.cfg.autostart && !autostart::points_to_current_exe() {
            if let Err(e) = autostart::set(true) {
                log::warn!("修正开机自启路径失败: {e:#}");
            }
        }

        self.tray = match tray::create(&self.cfg) {
            Ok(t) => Some(t),
            Err(e) => {
                log::error!("托盘创建失败: {e:#}");
                None
            }
        };

        self.spawn_wallpapers(target);
        self.layout = layout_signature(target);
        self.next_tick = Instant::now() + Duration::from_secs(5);
        self.next_fs_check = Instant::now() + Duration::from_millis(300);
        log::info!(
            "启动完成，壁纸窗口数 = {} / 显示器 {}（显示范围 {:?}）",
            self.wallpapers.len(),
            self.monitor_count,
            self.cfg.display_scope
        );
    }

    fn spawn_wallpapers(&mut self, target: &EventLoopWindowTarget<UserEvent>) {
        self.wallpapers.clear();
        if self.workerw == 0 {
            self.workerw = desktop::find_workerw();
        }
        let monitors: Vec<_> = target.available_monitors().collect();
        self.monitor_count = monitors.len();
        if monitors.is_empty() {
            log::error!("未枚举到任何显示器");
            return;
        }
        let primary = target.primary_monitor();
        for monitor in &monitors {
            let selected = match self.cfg.display_scope {
                DisplayScope::All => true,
                DisplayScope::Primary => primary.as_ref().map_or(true, |p| p == monitor),
                DisplayScope::Secondary => primary.as_ref().map_or(false, |p| p != monitor),
            };
            if !selected {
                continue;
            }
            match WallpaperWindow::new(target, &self.cfg, monitor, self.workerw) {
                Ok(w) => self.wallpapers.push(w),
                Err(e) => log::error!("显示器 {:?} 壁纸创建失败: {e:#}", monitor.name()),
            }
        }
        self.apply_visibility();
    }

    fn rebuild(&mut self, target: &EventLoopWindowTarget<UserEvent>) {
        log::info!("重建全部壁纸窗口");
        self.beat_waiting = false;
        self.spawn_wallpapers(target);
        self.layout = layout_signature(target);
    }

    fn tick(&mut self, target: &EventLoopWindowTarget<UserEvent>) {
        self.ticks += 1;

        let layout = layout_signature(target);
        if !self.layout.is_empty() && layout != self.layout {
            // 半守护：分辨率/缩放/热插拔不自动重建，避免用户中途看到闪屏。
            log::warn!("显示器布局变化，半守护模式不自动重建，请重启 wall");
            if let Some(t) = &self.tray {
                t.set_tooltip("wall · 显示器布局变化，请重启");
            }
            self.layout = layout;
        }

        let workerw = desktop::find_workerw();
        if workerw != 0 {
            self.workerw = workerw;
        }
        for w in &mut self.wallpapers {
            w.ensure_attached(self.workerw);
        }

        if self.ticks % 3 == 0 {
            self.check_heartbeat(target);
        }

        // 5s 一次，窗口正好等于 CPU 采样窗口。
        self.stats.poll();
        self.push_stats();

        self.next_tick = Instant::now() + Duration::from_secs(5);
    }

    /// 把进程占用推给每个壁纸页面（页面自己决定怎么显示）。
    fn push_stats(&self) {
        let Some(s) = self.stats.latest() else {
            return;
        };
        let js = format!(
            "window.__wallStats&&window.__wallStats({{cpu:{:.1},mem:{},sysCpu:{:.1},sysMem:{:.0}}});",
            s.cpu_percent, s.mem_mb, s.sys_cpu_percent, s.sys_mem_percent
        );
        log::debug!(
            "占用采样: cpu={:.1}% mem={}MB sysCpu={:.1}% sysMem={:.0}% ({} 个壁纸页)",
            s.cpu_percent,
            s.mem_mb,
            s.sys_cpu_percent,
            s.sys_mem_percent,
            self.wallpapers.len()
        );
        for w in &self.wallpapers {
            if let Err(e) = w.webview.evaluate_script(&js) {
                log::debug!("推送占用数据失败: {e}");
            }
        }
    }

    fn check_heartbeat(&mut self, target: &EventLoopWindowTarget<UserEvent>) {
        if self.wallpapers.is_empty() {
            return;
        }

        if self.beat_waiting {
            let got = self.beat.load(Ordering::Relaxed);
            let total = self.wallpapers.len() as u32;
            if got < total {
                log::warn!("WebView2 心跳缺失（{got}/{total}），重建壁纸窗口");
                self.rebuild(target);
                return;
            }
        }

        self.beat.store(0, Ordering::Relaxed);
        self.beat_waiting = true;
        for w in &self.wallpapers {
            let beat = Arc::clone(&self.beat);
            if let Err(e) = w.webview.evaluate_script_with_callback(
                "String(window.__wall_beat=(window.__wall_beat||0)+1)",
                move |_| {
                    beat.fetch_add(1, Ordering::Relaxed);
                },
            ) {
                log::debug!("心跳发送失败: {e}");
            }
        }
    }

    fn handle_menu(
        &mut self,
        id: String,
        target: &EventLoopWindowTarget<UserEvent>,
        control_flow: &mut ControlFlow,
    ) {
        log::debug!("托盘菜单: {id}");

        if let Some(wallpaper) = id.strip_prefix(tray::ID_WALLPAPER_PREFIX) {
            self.switch_wallpaper(target, wallpaper.to_string());
            return;
        }

        match id.as_str() {
            tray::ID_OPEN => self.open_settings(target),
            tray::ID_RELOAD => self.rebuild(target),
            tray::ID_PAUSE => {
                self.cfg.pause = !self.cfg.pause;
                self.apply_visibility();
                self.persist();
            }
            tray::ID_PAUSE_FULLSCREEN => {
                self.cfg.pause_on_fullscreen = !self.cfg.pause_on_fullscreen;
                self.check_fullscreen();
                self.persist();
            }
            tray::ID_MUTE => {
                self.cfg.muted = !self.cfg.muted;
                self.apply_mute();
                self.persist();
            }
            tray::ID_AUTOSTART => {
                let want = !self.cfg.autostart;
                match autostart::set(want) {
                    Ok(()) => self.cfg.autostart = want,
                    Err(e) => log::error!("切换开机自启失败: {e:#}"),
                }
                self.persist();
            }
            tray::ID_FOLDER => self.open_wallpapers_dir(),
            tray::ID_QUIT => {
                log::info!("托盘退出");
                *control_flow = ControlFlow::Exit;
                return;
            }
            _ => return,
        }
        self.sync_tray();
        self.push_state();
    }

    fn pump(&mut self) {
        // 菜单事件已经走 UserEvent 转发；托盘图标点击目前没有用途，排空避免堆积。
        while TrayIconEvent::receiver().try_recv().is_ok() {}
    }

    fn handle_ipc(&mut self, body: String, target: &EventLoopWindowTarget<UserEvent>) {
        let msg = match serde_json::from_str::<IpcMsg>(&body) {
            Ok(m) => m,
            Err(e) => {
                log::warn!("IPC 解析失败: {e} · {body}");
                return;
            }
        };
        let IpcMsg { cmd, id, value } = msg;

        let reply = match cmd.as_str() {
            "init" | "list" => json!({ "ok": true, "state": self.state_json() }),

            "set" => {
                let want = id.unwrap_or_default();
                if self.switch_wallpaper(target, want.clone()) {
                    json!({ "ok": true, "state": self.state_json() })
                } else {
                    json!({ "ok": false, "error": format!("壁纸包不存在: {want}") })
                }
            }

            "mute" => {
                self.cfg.muted = value.as_ref().and_then(|v| v.as_bool()).unwrap_or(true);
                self.apply_mute();
                self.persist();
                self.sync_tray();
                json!({ "ok": true, "state": self.state_json() })
            }

            "pause" => {
                self.cfg.pause = value.as_ref().and_then(|v| v.as_bool()).unwrap_or(false);
                self.apply_visibility();
                self.persist();
                self.sync_tray();
                json!({ "ok": true, "state": self.state_json() })
            }

            "fullscreenPause" => {
                self.cfg.pause_on_fullscreen =
                    value.as_ref().and_then(|v| v.as_bool()).unwrap_or(true);
                self.check_fullscreen();
                self.persist();
                self.sync_tray();
                json!({ "ok": true, "state": self.state_json() })
            }

            "scope" => {
                let raw = value.as_ref().and_then(|v| v.as_str()).unwrap_or("");
                match DisplayScope::parse(raw) {
                    Some(scope) => {
                        self.cfg.display_scope = scope;
                        self.persist();
                        self.rebuild(target);
                        self.sync_tray();
                        json!({ "ok": true, "state": self.state_json() })
                    }
                    None => json!({ "ok": false, "error": format!("未知显示范围: {raw}") }),
                }
            }

            "autostart" => {
                let want = value.as_ref().and_then(|v| v.as_bool()).unwrap_or(false);
                match autostart::set(want) {
                    Ok(()) => {
                        self.cfg.autostart = want;
                        self.persist();
                        self.sync_tray();
                        json!({ "ok": true, "state": self.state_json() })
                    }
                    Err(e) => json!({ "ok": false, "error": format!("{e:#}") }),
                }
            }

            "reload" => {
                self.rebuild(target);
                self.sync_tray();
                json!({ "ok": true, "state": self.state_json() })
            }

            "openFolder" => {
                self.open_wallpapers_dir();
                json!({ "ok": true })
            }

            "close" => {
                if let Some(s) = &self.settings {
                    s.window.set_visible(false);
                }
                json!({ "ok": true })
            }

            other => json!({ "ok": false, "error": format!("未知命令: {other}") }),
        };

        if let Some(s) = &self.settings {
            let js = format!("window.__wall&&window.__wall.onReply({reply});");
            if let Err(e) = s.webview.evaluate_script(&js) {
                log::debug!("IPC 回包失败: {e}");
            }
        }
    }

    fn open_settings(&mut self, target: &EventLoopWindowTarget<UserEvent>) {
        if self.settings.is_none() {
            let started = Instant::now();
            match settings_window::create(target, self.proxy.clone()) {
                Ok(s) => {
                    log::info!(
                        "设置窗口首次创建耗时 {} ms",
                        started.elapsed().as_millis()
                    );
                    self.settings = Some(s);
                }
                Err(e) => {
                    log::error!("设置窗口创建失败: {e:#}");
                    return;
                }
            }
        }
        if let Some(s) = &self.settings {
            s.window.set_visible(true);
            s.window.set_focus();
        }
        self.push_state();
    }

    fn on_close(&mut self, window_id: tao::window::WindowId) {
        // 设置窗口点 × 只隐藏；退出统一走托盘。
        if let Some(s) = &self.settings {
            if s.window.id() == window_id {
                s.window.set_visible(false);
            }
        }
    }

    /// 每约 1s 检查一次前台是否出现铺满某块屏的窗口；只在状态变化时动窗口。
    fn check_fullscreen(&mut self) {
        let next = if self.cfg.pause_on_fullscreen {
            desktop::fullscreen_monitor()
        } else {
            None
        };
        if next == self.covered_monitor {
            return;
        }
        log::debug!("全屏检测: {:?} -> {:?}", self.covered_monitor, next);
        self.covered_monitor = next;
        self.apply_visibility();
    }

    /// 最终可见性 = 未手动暂停 && 未被全屏应用盖住（只作用于当前有壁纸窗口的屏）。
    fn apply_visibility(&mut self) {
        let covered = self.covered_monitor.clone();
        let auto_pause = self.cfg.pause_on_fullscreen;
        for w in &self.wallpapers {
            let is_covered = auto_pause
                && covered
                    .as_deref()
                    .map_or(false, |name| w.covers_monitor(name));
            w.set_paused(self.cfg.pause || is_covered);
        }
    }

    fn apply_mute(&mut self) {
        let muted = self.cfg.muted;
        let js = format!(
            "window.__WALL_MUTED={muted};document.querySelectorAll('video,audio').forEach(function(e){{e.muted={muted};}});",
            muted = muted
        );
        for w in &self.wallpapers {
            let _ = w.webview.evaluate_script(&js);
        }
    }

    /// 切换壁纸。
    ///
    /// 这里刻意重建壁纸窗口，而不是对同一个 WebView 调 `load_url`。
    /// 同一个 renderer 里导航后，旧页面可能整份留在 BFCache，V8 堆和 GPU
    /// 图块也会维持高水位，所以“池塘 → 极光”这种切换会让内存停在池塘的
    /// 峰值附近；把旧 WebView 直接 drop（内部 `controller.Close()`）才能让
    /// 旧 renderer 进程退出，回到接近直接启动极光的占用。
    fn switch_wallpaper(
        &mut self,
        target: &EventLoopWindowTarget<UserEvent>,
        want: String,
    ) -> bool {
        if config::find_wallpaper(&want).is_none() {
            log::warn!("壁纸包不存在: {want}");
            return false;
        }
        if self.cfg.wallpaper == want && !self.wallpapers.is_empty() {
            return true;
        }
        log::info!("切换壁纸: {} -> {want}", self.cfg.wallpaper);
        self.cfg.wallpaper = want;
        self.rebuild(target);
        self.persist();
        self.sync_tray();
        self.push_state();
        // 新页面刚创建，先把上一次采样推过去，HUD 不用空等 5s。
        self.push_stats();
        true
    }

    fn persist(&self) {
        if let Err(e) = self.cfg.save() {
            log::error!("保存配置失败: {e:#}");
        }
    }

    fn sync_tray(&self) {
        if let Some(t) = &self.tray {
            t.sync(&self.cfg);
        }
    }

    fn push_state(&self) {
        if let Some(s) = &self.settings {
            let js = format!(
                "window.__wall&&window.__wall.onState({});",
                self.state_json()
            );
            let _ = s.webview.evaluate_script(&js);
        }
    }

    fn open_wallpapers_dir(&self) {
        let dir = config::wallpapers_dir();
        let _ = std::fs::create_dir_all(&dir);
        if let Err(e) = std::process::Command::new("explorer").arg(&dir).spawn() {
            log::error!("打开壁纸目录失败: {e}");
        }
    }

    fn state_json(&self) -> serde_json::Value {
        json!({
            "wallpaper": &self.cfg.wallpaper,
            "muted": self.cfg.muted,
            "autostart": self.cfg.autostart,
            "pause": self.cfg.pause,
            "pauseOnFullscreen": self.cfg.pause_on_fullscreen,
            "displayScope": self.cfg.display_scope,
            "monitorCount": self.monitor_count,
            "version": env!("CARGO_PKG_VERSION"),
            "root": config::wallpapers_dir().display().to_string(),
            "wallpapers": config::list_wallpapers(),
        })
    }

    fn shutdown(&self) {
        log::info!("退出，保存配置");
        if let Err(e) = self.cfg.save() {
            log::error!("退出时保存配置失败: {e:#}");
        }
    }
}

fn layout_signature(target: &EventLoopWindowTarget<UserEvent>) -> Vec<(i32, i32, u32, u32)> {
    target
        .available_monitors()
        .map(|m| {
            let p = m.position();
            let s = m.size();
            (p.x, p.y, s.width, s.height)
        })
        .collect()
}
