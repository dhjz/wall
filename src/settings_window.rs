//! 设置窗口：普通带边框窗口，加载内置设置页，通过 IPC 与 Rust 通信。

use anyhow::{Context, Result};
use tao::dpi::LogicalSize;
use tao::event_loop::{EventLoopProxy, EventLoopWindowTarget};
use tao::window::{Window, WindowBuilder};
use wry::WebViewBuilder;
#[cfg(windows)]
use wry::WebViewBuilderExtWindows;

use crate::protocol;
use crate::wallpaper::BROWSER_ARGS;
use crate::UserEvent;

pub struct SettingsWindow {
    pub window: Window,
    pub webview: wry::WebView,
}

pub fn create(
    target: &EventLoopWindowTarget<UserEvent>,
    proxy: EventLoopProxy<UserEvent>,
) -> Result<SettingsWindow> {
    let window = WindowBuilder::new()
        .with_title("wall · 设置")
        .with_inner_size(LogicalSize::new(1000.0, 680.0))
        .with_min_inner_size(LogicalSize::new(820.0, 560.0))
        .with_visible(false)
        .build(target)
        .context("创建设置窗口失败")?;

    let webview = WebViewBuilder::new()
        .with_url("http://wall.localhost/settings/index.html")
        .with_custom_protocol("wall".into(), protocol::handle)
        // 与壁纸窗口用同一套启动参数：WebView2 要求共用数据目录的实例参数一致。
        .with_additional_browser_args(BROWSER_ARGS)
        .with_ipc_handler(move |request| {
            // 页面发出的每条消息都转到主线程处理，避免跨线程碰 HWND。
            let _ = proxy.send_event(UserEvent::Ipc(request.body().clone()));
        })
        .with_devtools(cfg!(debug_assertions))
        .with_background_color((16, 17, 22, 255))
        .build(&window)
        .context("创建设置页 WebView 失败")?;

    window.set_visible(true);
    window.set_focus();

    Ok(SettingsWindow { window, webview })
}
