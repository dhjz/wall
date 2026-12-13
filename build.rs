//! 构建脚本：把 icons\wall.ico 与版本信息嵌进 exe。
//!
//! Windows 的 exe 图标只能来自 PE 资源，Rust 没法直接指定，所以用 GNU 的 `windres`
//! 把 `icons/wall.rc` 编译成一个 COFF 对象，再通过 `cargo:rustc-link-arg` 交给链接器。
//!
//! 找不到 windres 时只打 warning、不阻断构建（MSVC 工具链或精简环境仍能编出可用的 exe，
//! 只是没有自定义图标）。

use std::path::{Path, PathBuf};
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=icons/wall.rc");
    println!("cargo:rerun-if-changed=icons/wall.ico");
    println!("cargo:rerun-if-changed=icons/tray-64.rgba");

    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    let Some(windres) = find_windres() else {
        println!("cargo:warning=未找到 windres，wall.exe 将使用默认图标（跑 icons\\render-icons.ps1 不会解决这个问题，需要 binutils）");
        return;
    };

    let out = PathBuf::from(std::env::var("OUT_DIR").expect("OUT_DIR 缺失"));
    let obj = out.join("wall_res.o");
    let obj_str = obj.to_string_lossy().into_owned();

    let status = Command::new(&windres)
        .args(["-I", "icons", "-i", "icons/wall.rc", "-o", &obj_str, "-O", "coff"])
        .status();

    match status {
        Ok(s) if s.success() && obj.is_file() => {
            println!("cargo:rustc-link-arg={obj_str}");
        }
        Ok(s) => println!("cargo:warning=windres 退出码 {:?}，exe 没有自定义图标", s.code()),
        Err(e) => println!("cargo:warning=调用 windres 失败: {e}，exe 没有自定义图标"),
    }
}

/// 找 windres：优先环境变量，其次 GNU 工具链的常见位置，最后扫 PATH。
fn find_windres() -> Option<String> {
    if let Ok(v) = std::env::var("WINDRES") {
        if Path::new(&v).is_file() {
            return Some(v);
        }
    }
    for p in [
        r"M:\msys64\ucrt64\bin\windres.exe",
        r"C:\msys64\ucrt64\bin\windres.exe",
        r"M:\msys64\mingw64\bin\windres.exe",
    ] {
        if Path::new(p).is_file() {
            return Some(p.to_string());
        }
    }
    let path = std::env::var("PATH").ok()?;
    path.split(';')
        .map(|d| Path::new(d).join("windres.exe"))
        .find(|c| c.is_file())
        .map(|c| c.to_string_lossy().into_owned())
}
