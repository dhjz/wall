//! 开机自启：只动 `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`，不需要管理员。

use anyhow::{bail, Context, Result};

const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const VALUE_NAME: &str = "wall";
const KEY_SET_VALUE: u32 = 0x0002;
const REG_SZ: u32 = 1;
const HKEY_CURRENT_USER: isize = 0x8000_0001u32 as i32 as isize;

type Hkey = isize;

#[link(name = "advapi32")]
extern "system" {
    fn RegOpenKeyExW(
        hKey: Hkey,
        lpSubKey: *const u16,
        ulOptions: u32,
        samDesired: u32,
        phkResult: *mut Hkey,
    ) -> i32;
    fn RegSetValueExW(
        hKey: Hkey,
        lpValueName: *const u16,
        reserved: u32,
        dwType: u32,
        lpData: *const u8,
        cbData: u32,
    ) -> i32;
    fn RegDeleteValueW(hKey: Hkey, lpValueName: *const u16) -> i32;
    fn RegQueryValueExW(
        hKey: Hkey,
        lpValueName: *const u16,
        lpReserved: *mut u32,
        lpType: *mut u32,
        lpData: *mut u8,
        lpcbData: *mut u32,
    ) -> i32;
    fn RegCloseKey(hKey: Hkey) -> i32;
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn exe_command() -> Result<String> {
    let exe = std::env::current_exe().context("读取 exe 路径失败")?;
    Ok(format!("\"{}\"", exe.display()))
}

fn read_value() -> String {
    unsafe {
        let mut key: Hkey = 0;
        let sub = wide(RUN_KEY);
        if RegOpenKeyExW(HKEY_CURRENT_USER, sub.as_ptr(), 0, 0x20019, &mut key) != 0 {
            return String::new();
        }
        let name = wide(VALUE_NAME);
        let mut buf = vec![0u16; 1024];
        let mut cb = (buf.len() * 2) as u32;
        let mut ty = 0u32;
        let rc = RegQueryValueExW(
            key,
            name.as_ptr(),
            std::ptr::null_mut(),
            &mut ty,
            buf.as_mut_ptr() as *mut u8,
            &mut cb,
        );
        RegCloseKey(key);
        if rc != 0 {
            return String::new();
        }
        let len = (cb as usize / 2).min(buf.len());
        String::from_utf16_lossy(&buf[..len])
            .trim_end_matches('\0')
            .to_string()
    }
}

#[allow(dead_code)]
pub fn is_enabled() -> bool {
    !read_value().is_empty()
}

/// 诊断用：返回注册表里的原始命令。
#[allow(dead_code)]
pub fn current_registry_value() -> String {
    read_value()
}

/// 便携模式下 exe 可能被移动，启动时校验注册表是否仍指向当前路径。
pub fn points_to_current_exe() -> bool {
    let Ok(cur) = exe_command() else {
        return false;
    };
    read_value().eq_ignore_ascii_case(&cur)
}

pub fn set(enabled: bool) -> Result<()> {
    if enabled {
        let command = exe_command()?;
        let data: Vec<u16> = command.encode_utf16().chain(std::iter::once(0)).collect();
        unsafe {
            let mut key: Hkey = 0;
            let sub = wide(RUN_KEY);
            let rc = RegOpenKeyExW(HKEY_CURRENT_USER, sub.as_ptr(), 0, KEY_SET_VALUE, &mut key);
            if rc != 0 {
                bail!("打开注册表 Run 键失败（code {rc}）");
            }
            let name = wide(VALUE_NAME);
            let rc = RegSetValueExW(
                key,
                name.as_ptr(),
                0,
                REG_SZ,
                data.as_ptr() as *const u8,
                (data.len() * 2) as u32,
            );
            RegCloseKey(key);
            if rc != 0 {
                bail!("写入开机自启失败（code {rc}）");
            }
        }
    } else {
        unsafe {
            let mut key: Hkey = 0;
            let sub = wide(RUN_KEY);
            let rc = RegOpenKeyExW(HKEY_CURRENT_USER, sub.as_ptr(), 0, KEY_SET_VALUE, &mut key);
            if rc != 0 {
                return Ok(());
            }
            let name = wide(VALUE_NAME);
            let _ = RegDeleteValueW(key, name.as_ptr());
            RegCloseKey(key);
        }
    }
    Ok(())
}
