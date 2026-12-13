//! 托盘菜单。图标来自 `icons/tray-64.rgba`（`icons/render-icons.ps1` 从 SVG 生成，
//! 构建时 include_bytes! 进二进制，运行时不依赖外部文件）。

use anyhow::Result;
use tray_icon::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, TrayIcon, TrayIconBuilder};

use crate::config::Config;

/// 64×64 RGBA 原始像素，和 `icons/render-icons.ps1` 的输出一致。
const TRAY_ICON_RGBA: &[u8] = include_bytes!("../icons/tray-64.rgba");
const TRAY_ICON_SIZE: u32 = 64;

pub const ID_OPEN: &str = "open";
pub const ID_RELOAD: &str = "reload";
pub const ID_PAUSE: &str = "pause";
pub const ID_MUTE: &str = "mute";
pub const ID_AUTOSTART: &str = "autostart";
pub const ID_FOLDER: &str = "folder";
pub const ID_QUIT: &str = "quit";

pub struct Tray {
    icon: TrayIcon,
    pause: CheckMenuItem,
    mute: CheckMenuItem,
    autostart: CheckMenuItem,
}

pub fn create(cfg: &Config) -> Result<Tray> {
    let menu = Menu::new();

    let open = MenuItem::with_id(ID_OPEN, "打开设置…", true, None);
    let reload = MenuItem::with_id(ID_RELOAD, "重新加载壁纸", true, None);
    let pause = CheckMenuItem::with_id(ID_PAUSE, "暂停壁纸", true, cfg.pause, None);
    let mute = CheckMenuItem::with_id(ID_MUTE, "静音", true, cfg.muted, None);
    let autostart = CheckMenuItem::with_id(ID_AUTOSTART, "开机自启", true, cfg.autostart, None);
    let folder = MenuItem::with_id(ID_FOLDER, "打开壁纸目录", true, None);
    let quit = MenuItem::with_id(ID_QUIT, "退出 wall", true, None);

    menu.append(&open)?;
    menu.append(&reload)?;
    menu.append(&PredefinedMenuItem::separator())?;
    menu.append(&pause)?;
    menu.append(&mute)?;
    menu.append(&autostart)?;
    menu.append(&PredefinedMenuItem::separator())?;
    menu.append(&folder)?;
    menu.append(&quit)?;

    let icon = TrayIconBuilder::new()
        .with_menu(Box::new(menu))
        .with_tooltip("wall · 动态桌面壁纸")
        .with_icon(tray_icon())
        .build()?;

    Ok(Tray {
        icon,
        pause,
        mute,
        autostart,
    })
}

impl Tray {
    /// 把配置状态同步到菜单勾选状态。
    pub fn sync(&self, cfg: &Config) {
        self.pause.set_checked(cfg.pause);
        self.mute.set_checked(cfg.muted);
        self.autostart.set_checked(cfg.autostart);
    }

    pub fn set_tooltip(&self, text: &str) {
        if let Err(e) = self.icon.set_tooltip(Some(text)) {
            log::debug!("设置托盘提示失败: {e}");
        }
    }
}

/// 托盘图标：直接用预生成的 64×64 RGBA，避免运行时再画一遍。
fn tray_icon() -> Icon {
    Icon::from_rgba(TRAY_ICON_RGBA.to_vec(), TRAY_ICON_SIZE, TRAY_ICON_SIZE).unwrap_or_else(|e| {
        log::warn!("托盘图标加载失败（{e}），退回白色占位图标");
        Icon::from_rgba(vec![255, 255, 255, 255], 1, 1).expect("1x1 图标构造失败")
    })
}
