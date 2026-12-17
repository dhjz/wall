//! 托盘菜单。图标来自 `icons/tray-64.rgba`（`icons/render-icons.ps1` 从 SVG 生成，
//! 构建时 include_bytes! 进二进制，运行时不依赖外部文件）。

use std::cell::RefCell;

use anyhow::Result;
use tray_icon::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem, Submenu};
use tray_icon::{Icon, TrayIcon, TrayIconBuilder};

use crate::config::{self, Config};

/// 64×64 RGBA 原始像素，和 `icons/render-icons.ps1` 的输出一致。
const TRAY_ICON_RGBA: &[u8] = include_bytes!("../icons/tray-64.rgba");
const TRAY_ICON_SIZE: u32 = 64;

pub const ID_OPEN: &str = "open";
pub const ID_RELOAD: &str = "reload";
pub const ID_PAUSE: &str = "pause";
pub const ID_PAUSE_FULLSCREEN: &str = "pause_fullscreen";
pub const ID_MUTE: &str = "mute";
pub const ID_AUTOSTART: &str = "autostart";
pub const ID_FOLDER: &str = "folder";
pub const ID_QUIT: &str = "quit";

/// 壁纸菜单项的 id 前缀，后面直接拼壁纸包 id。
pub const ID_WALLPAPER_PREFIX: &str = "wp:";

pub struct Tray {
    icon: TrayIcon,
    wallpaper_menu: Submenu,
    /// 菜单项本身也要持有：`Submenu` 里存的只是 Rc，丢了它勾选状态就没法更新。
    wallpaper_items: RefCell<Vec<CheckMenuItem>>,
    pause: CheckMenuItem,
    pause_fullscreen: CheckMenuItem,
    mute: CheckMenuItem,
    autostart: CheckMenuItem,
}

pub fn create(cfg: &Config) -> Result<Tray> {
    let menu = Menu::new();

    let open = MenuItem::with_id(ID_OPEN, "打开设置…", true, None);
    let reload = MenuItem::with_id(ID_RELOAD, "重新加载壁纸", true, None);
    let wallpaper_menu = Submenu::new("壁纸", true);
    let wallpaper_items = RefCell::new(Vec::new());
    fill_wallpapers(&wallpaper_menu, &wallpaper_items, cfg);
    let pause = CheckMenuItem::with_id(ID_PAUSE, "暂停壁纸", true, cfg.pause, None);
    let pause_fullscreen = CheckMenuItem::with_id(
        ID_PAUSE_FULLSCREEN,
        "全屏时暂停壁纸",
        true,
        cfg.pause_on_fullscreen,
        None,
    );
    let mute = CheckMenuItem::with_id(ID_MUTE, "静音", true, cfg.muted, None);
    let autostart = CheckMenuItem::with_id(ID_AUTOSTART, "开机自启", true, cfg.autostart, None);
    let folder = MenuItem::with_id(ID_FOLDER, "打开壁纸目录", true, None);
    let quit = MenuItem::with_id(ID_QUIT, "退出 wall", true, None);

    menu.append(&open)?;
    menu.append(&wallpaper_menu)?;
    menu.append(&reload)?;
    menu.append(&PredefinedMenuItem::separator())?;
    menu.append(&pause)?;
    menu.append(&pause_fullscreen)?;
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
        wallpaper_menu,
        wallpaper_items,
        pause,
        pause_fullscreen,
        mute,
        autostart,
    })
}

impl Tray {
    /// 把配置状态同步到菜单勾选状态，并刷新壁纸列表。
    ///
    /// 只在托盘/设置页操作后调用，不是每 tick 都跑，重建子菜单的开销可以忽略。
    pub fn sync(&self, cfg: &Config) {
        self.pause.set_checked(cfg.pause);
        self.pause_fullscreen.set_checked(cfg.pause_on_fullscreen);
        self.mute.set_checked(cfg.muted);
        self.autostart.set_checked(cfg.autostart);
        fill_wallpapers(&self.wallpaper_menu, &self.wallpaper_items, cfg);
    }

    pub fn set_tooltip(&self, text: &str) {
        if let Err(e) = self.icon.set_tooltip(Some(text)) {
            log::debug!("设置托盘提示失败: {e}");
        }
    }
}

/// 重建「壁纸」子菜单。当前壁纸用 CheckMenuItem 的勾选状态表示。
fn fill_wallpapers(menu: &Submenu, items: &RefCell<Vec<CheckMenuItem>>, cfg: &Config) {
    // 每次重建：壁纸目录里可能刚新增/删除了壁纸包。
    while menu.remove_at(0).is_some() {}

    let mut items = items.borrow_mut();
    items.clear();

    let list = config::list_wallpapers();
    if list.is_empty() {
        let empty = MenuItem::new("（没有壁纸包）", false, None);
        let _ = menu.append(&empty);
        return;
    }

    for wp in list {
        let id = format!("{ID_WALLPAPER_PREFIX}{}", wp.id);
        // Windows 菜单里 & 是助记符，名字里真带 & 时要转义。
        let label = wp.name.replace('&', "&&");
        let item = CheckMenuItem::with_id(id, label, true, wp.id == cfg.wallpaper, None);
        if menu.append(&item).is_ok() {
            items.push(item);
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
