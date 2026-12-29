//! Only the user's explicit login toggle can change this application's Run
//! value. Never take over a different command, version or installation.
use super::*;
use std::ffi::c_void;
use std::os::windows::ffi::OsStrExt;
const PATH: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const NAME: &str = "MoniHop.Rust";
const CURRENT_USER: H = -2147483647;
#[link(name = "advapi32")]
unsafe extern "system" {
    fn RegGetValueW(
        key: H,
        path: *const u16,
        name: *const u16,
        flags: u32,
        ty: *mut u32,
        data: *mut c_void,
        len: *mut u32,
    ) -> i32;
    fn RegSetKeyValueW(
        key: H,
        path: *const u16,
        name: *const u16,
        ty: u32,
        data: *const c_void,
        len: u32,
    ) -> i32;
    fn RegDeleteKeyValueW(key: H, path: *const u16, name: *const u16) -> i32;
}
fn command() -> Result<Vec<u16>, String> {
    let exe = std::env::current_exe().map_err(|_| "无法确定程序路径。")?;
    let mut command = vec![34];
    command.extend(exe.as_os_str().encode_wide());
    command.extend([34, 0]);
    if command.len() > 260 {
        return Err("程序路径太长，无法配置登录启动。".into());
    }
    Ok(command)
}
pub(super) fn enabled() -> Result<bool, String> {
    let mut data = [0u16; 261];
    let mut len = std::mem::size_of_val(&data) as u32;
    let code = unsafe {
        RegGetValueW(
            CURRENT_USER,
            wide(PATH).as_ptr(),
            wide(NAME).as_ptr(),
            2,
            std::ptr::null_mut(),
            data.as_mut_ptr().cast(),
            &mut len,
        )
    };
    match code {
        2 => Ok(false),
        0 if data.get(..len as usize / 2) == Some(command()?.as_slice()) => Ok(true),
        0 => Err("另一个版本已配置登录启动，未覆盖。".into()),
        _ => Err("无法读取本用户登录启动设置。".into()),
    }
}
pub(super) fn set(on: bool) -> Result<(), String> {
    if enabled()? == on {
        return Ok(());
    }
    let code = if on {
        let cmd = command()?;
        unsafe {
            RegSetKeyValueW(
                CURRENT_USER,
                wide(PATH).as_ptr(),
                wide(NAME).as_ptr(),
                1,
                cmd.as_ptr().cast(),
                (2 * cmd.len()) as u32,
            )
        }
    } else {
        unsafe { RegDeleteKeyValueW(CURRENT_USER, wide(PATH).as_ptr(), wide(NAME).as_ptr()) }
    };
    if code != 0 || enabled()? != on {
        return Err("无法确认登录设置，请检查本用户的启动权限。".into());
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn login_status_read_never_edits_a_different_executable() {
        let cmd = command().unwrap();
        assert_eq!(cmd[0], 34);
        assert_eq!(cmd[cmd.len() - 2..], [34, 0]);
        // The test binary will normally see no value or one owned by another build.
        if let Err(reason) = enabled() {
            assert!(!reason.is_empty());
        }
    }
}
