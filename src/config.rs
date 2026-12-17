//! 配置与壁纸包发现。
//!
//! 便携模式：`config.json` 永远和 `wall.exe` 同目录，程序被移动后配置跟着走。

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

/// 壁纸显示在哪些显示器上。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DisplayScope {
    /// 全部显示器（默认）。
    All,
    /// 仅主显示器。
    Primary,
    /// 仅副显示器（所有非主屏）。
    Secondary,
}

impl Default for DisplayScope {
    fn default() -> Self {
        Self::All
    }
}

impl DisplayScope {
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "all" => Some(Self::All),
            "primary" => Some(Self::Primary),
            "secondary" => Some(Self::Secondary),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Config {
    /// 当前壁纸包 id（`assets/wallpapers/<id>/`）
    #[serde(default = "default_wallpaper")]
    pub wallpaper: String,
    /// 是否静音（默认静音：穿透窗口拿不到用户手势，有声播放本来就会被拦）
    #[serde(default = "default_true")]
    pub muted: bool,
    /// 开机自启（HKCU Run）
    #[serde(default)]
    pub autostart: bool,
    /// 暂停壁纸渲染（隐藏窗口，省电）
    #[serde(default)]
    pub pause: bool,
    /// 壁纸显示范围：全部 / 仅主屏 / 仅副屏。
    #[serde(default)]
    pub display_scope: DisplayScope,
    /// 前台有全屏应用时，暂停它所在屏幕的壁纸（默认开启）。
    #[serde(default = "default_true")]
    pub pause_on_fullscreen: bool,
}

fn default_wallpaper() -> String {
    "demo-neon".to_string()
}

fn default_true() -> bool {
    true
}

impl Default for Config {
    fn default() -> Self {
        Self {
            wallpaper: default_wallpaper(),
            muted: true,
            autostart: false,
            pause: false,
            display_scope: DisplayScope::All,
            pause_on_fullscreen: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WallpaperInfo {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Default, Deserialize)]
struct Meta {
    #[serde(default)]
    name: Option<String>,
}

impl Config {
    /// 读取配置；文件缺失/损坏时返回默认值并立即落盘。
    pub fn load_or_init() -> Self {
        let path = config_path();
        if let Ok(text) = fs::read_to_string(&path) {
            // 有些编辑器会写成带 BOM 的 UTF-8，serde_json 会把 BOM 当非法字符。
            let text = text.trim_start_matches('\u{feff}');
            match serde_json::from_str::<Config>(text) {
                Ok(cfg) => return cfg,
                Err(e) => log::warn!("config.json 解析失败，改用默认配置: {e}"),
            }
        }
        let cfg = Config::default();
        if let Err(e) = cfg.save() {
            log::warn!("写入默认配置失败: {e:#}");
        }
        cfg
    }

    /// 原子写入：先写 .tmp 再 rename，避免断电留下半截 JSON。
    pub fn save(&self) -> Result<()> {
        let path = config_path();
        let tmp = path.with_extension("json.tmp");
        let text = serde_json::to_string_pretty(self)?;
        fs::write(&tmp, text).with_context(|| format!("写入 {}", tmp.display()))?;
        fs::rename(&tmp, &path).with_context(|| format!("替换 {}", path.display()))?;
        Ok(())
    }
}

pub fn exe_dir() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf))
        .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")))
}

pub fn config_path() -> PathBuf {
    exe_dir().join("config.json")
}

pub fn log_path() -> PathBuf {
    exe_dir().join("wall.log")
}

pub fn assets_dir() -> PathBuf {
    exe_dir().join("assets")
}

pub fn wallpapers_dir() -> PathBuf {
    assets_dir().join("wallpapers")
}

/// 扫描壁纸包目录：每个含 `index.html` 的子目录就是一个壁纸。
pub fn list_wallpapers() -> Vec<WallpaperInfo> {
    let root = wallpapers_dir();
    let mut out = Vec::new();
    let Ok(entries) = fs::read_dir(&root) else {
        log::warn!("壁纸目录不存在: {}", root.display());
        return out;
    };
    for entry in entries.flatten() {
        if !entry.file_type().map(|t| t.is_dir()).unwrap_or(false) {
            continue;
        }
        let dir = entry.path();
        if !dir.join("index.html").is_file() {
            continue;
        }
        let id = entry.file_name().to_string_lossy().to_string();
        let name = read_meta_name(&dir).unwrap_or_else(|| id.clone());
        out.push(WallpaperInfo { id, name });
    }
    out.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    out
}

fn read_meta_name(dir: &Path) -> Option<String> {
    let text = fs::read_to_string(dir.join("meta.json")).ok()?;
    let text = text.trim_start_matches('\u{feff}');
    serde_json::from_str::<Meta>(text).ok()?.name
}

/// 校验并定位一个壁纸包（防目录穿越）。
pub fn find_wallpaper(id: &str) -> Option<PathBuf> {
    if id.is_empty() || id.contains("..") || id.contains('\\') || id.contains('/') {
        return None;
    }
    let dir = wallpapers_dir().join(id);
    if dir.join("index.html").is_file() {
        Some(dir)
    } else {
        None
    }
}
