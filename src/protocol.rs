//! 自定义协议 `http://wall.localhost/…`，把设置页与壁纸包目录映射成"站点"。
//!
//! 用自定义协议而不是 `file://`：相对路径、fetch、模块加载、缓存控制都更正常。

use std::borrow::Cow;
use std::path::{Component, Path, PathBuf};

use wry::http::{Request, Response};

use crate::config;

pub fn handle(_id: wry::WebViewId<'_>, request: Request<Vec<u8>>) -> Response<Cow<'static, [u8]>> {
    let raw = request.uri().path().trim_start_matches('/').to_string();
    let path = percent_decode(&raw);

    let Some(file) = resolve(&path) else {
        log::debug!("[proto] 404: {path}");
        return not_found();
    };

    match std::fs::read(&file) {
        Ok(bytes) => {
            log::debug!("[proto] {} · {} bytes · {}", path, bytes.len(), mime_for(&file));
            Response::builder()
                .status(200)
                .header("Content-Type", mime_for(&file))
                .header("Cache-Control", "no-store")
                .body(Cow::Owned(bytes))
                .unwrap_or_else(|_| not_found())
        }
        Err(e) => {
            log::warn!("读取 {} 失败: {e}", file.display());
            not_found()
        }
    }
}

fn not_found() -> Response<Cow<'static, [u8]>> {
    Response::builder()
        .status(404)
        .header("Content-Type", "text/plain; charset=utf-8")
        .body(Cow::Borrowed(&b"404 not found"[..]))
        .expect("静态 404 响应构造不应失败")
}

fn resolve(path: &str) -> Option<PathBuf> {
    if path.is_empty() {
        return None;
    }

    let (root, rest) = if let Some(rest) = path.strip_prefix("wp/") {
        (config::wallpapers_dir(), rest)
    } else if let Some(rest) = path.strip_prefix("settings/") {
        (config::assets_dir().join("settings"), rest)
    } else {
        return None;
    };

    let mut file = root;
    for comp in Path::new(rest).components() {
        match comp {
            Component::Normal(seg) => file.push(seg),
            Component::CurDir => {}
            // 防目录穿越：任何 ParentDir/RootDir/Prefix 一律拒绝。
            _ => return None,
        }
    }

    if file.is_file() {
        Some(file)
    } else {
        None
    }
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).ok();
            if let Some(v) = hex.and_then(|h| u8::from_str_radix(h, 16).ok()) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn mime_for(path: &Path) -> &'static str {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    match ext.as_str() {
        "html" | "htm" => "text/html; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "json" => "application/json; charset=utf-8",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "gif" => "image/gif",
        "ico" => "image/x-icon",
        "woff2" => "font/woff2",
        "woff" => "font/woff",
        "ttf" => "font/ttf",
        "mp4" => "video/mp4",
        "webm" => "video/webm",
        "mp3" => "audio/mpeg",
        _ => "application/octet-stream",
    }
}
