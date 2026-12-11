use std::path::PathBuf;
use windows::core::{w, Error, Result, HRESULT, PCWSTR};
use windows::Win32::Foundation::{HWND, RECT, WIN32_ERROR};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST,
};
use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
use windows::Win32::System::Registry::{
    RegCloseKey, RegCreateKeyExW, RegDeleteTreeW, RegDeleteValueW, RegOpenKeyExW, RegSetValueExW,
    HKEY, HKEY_CURRENT_USER, KEY_SET_VALUE, REG_OPTION_NON_VOLATILE, REG_SZ,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetClassNameW, GetForegroundWindow, GetWindowLongPtrW, GetWindowRect, IsIconic, IsZoomed,
    GWL_STYLE, WS_CAPTION,
};

pub fn power_requires_pause() -> bool {
    let mut status = SYSTEM_POWER_STATUS::default();
    if let Err(error) = unsafe { GetSystemPowerStatus(&mut status) } {
        crate::config::log(&format!("GetSystemPowerStatus failed: {error}"));
        return false;
    }
    status.SystemStatusFlag != 0 || (status.ACLineStatus == 0 && status.BatteryFlag != 128)
}

pub fn is_true_fullscreen_foreground() -> bool {
    unsafe {
        let foreground = GetForegroundWindow();
        if foreground.0.is_null() || IsIconic(foreground).as_bool() || is_shell_window(foreground) {
            return false;
        }

        let mut class = [0u16; 128];
        if GetClassNameW(foreground, &mut class) == 0 {
            return false;
        }
        if GetWindowLongPtrW(foreground, GWL_STYLE) & WS_CAPTION.0 as isize != 0 {
            return false;
        }

        let mut window_rect = RECT::default();
        if GetWindowRect(foreground, &mut window_rect).is_err() {
            return false;
        }
        let monitor = MonitorFromWindow(foreground, MONITOR_DEFAULTTONEAREST);
        let mut monitor_info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if !GetMonitorInfoW(monitor, &mut monitor_info).as_bool() {
            return false;
        }
        const TOLERANCE: i32 = 2;
        window_rect.left <= monitor_info.rcMonitor.left + TOLERANCE
            && window_rect.top <= monitor_info.rcMonitor.top + TOLERANCE
            && window_rect.right >= monitor_info.rcMonitor.right - TOLERANCE
            && window_rect.bottom >= monitor_info.rcMonitor.bottom - TOLERANCE
    }
}

pub fn is_maximized_foreground() -> bool {
    unsafe {
        let foreground = GetForegroundWindow();
        !foreground.0.is_null()
            && !IsIconic(foreground).as_bool()
            && IsZoomed(foreground).as_bool()
            && !is_shell_window(foreground)
    }
}

unsafe fn is_shell_window(window: HWND) -> bool {
    let mut class = [0u16; 128];
    let length = unsafe { GetClassNameW(window, &mut class) };
    if length == 0 {
        return false;
    }
    matches!(
        String::from_utf16_lossy(&class[..length as usize]).as_str(),
        "Progman" | "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd"
    )
}

pub fn executable_path() -> Result<PathBuf> {
    std::env::current_exe().map_err(|error| {
        Error::new(
            HRESULT(0x80004005_u32 as i32),
            format!("Could not find executable path: {error}"),
        )
    })
}

pub fn set_startup(enabled: bool) -> Result<()> {
    let key_path: Vec<u16> = "Software\\Microsoft\\Windows\\CurrentVersion\\Run"
        .encode_utf16()
        .chain(Some(0))
        .collect();
    if !enabled {
        let mut key = HKEY::default();
        let open = unsafe {
            RegOpenKeyExW(
                HKEY_CURRENT_USER,
                PCWSTR(key_path.as_ptr()),
                Some(0),
                KEY_SET_VALUE,
                &mut key,
            )
        };
        if open.0 == 2 {
            return Ok(());
        }
        registry_result(open)?;
        let result = unsafe { RegDeleteValueW(key, w!("NativeVideoWallpaper")) };
        let _ = unsafe { RegCloseKey(key) };
        return if result.0 == 2 {
            Ok(())
        } else {
            registry_result(result)
        };
    }

    let executable = executable_path()?;
    let command = format!("\"{}\"", executable.display());
    let command: Vec<u16> = command.encode_utf16().chain(Some(0)).collect();
    write_registry_value(&key_path, w!("NativeVideoWallpaper"), &command)
}

pub fn set_shell_verb(enabled: bool) -> Result<()> {
    let key_path_text =
        "Software\\Classes\\SystemFileAssociations\\.mp4\\shell\\SetAsVideoWallpaper";
    let key_path: Vec<u16> = key_path_text.encode_utf16().chain(Some(0)).collect();
    if !enabled {
        let result = unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, PCWSTR(key_path.as_ptr())) };
        return if result.0 == 2 {
            Ok(())
        } else {
            registry_result(result)
        };
    }

    let executable = executable_path()?;
    let label: Vec<u16> = "Set as Video Wallpaper"
        .encode_utf16()
        .chain(Some(0))
        .collect();
    write_registry_value(&key_path, w!("MUIVerb"), &label)?;

    let command_key: Vec<u16> = format!("{key_path_text}\\command")
        .encode_utf16()
        .chain(Some(0))
        .collect();
    let command: Vec<u16> = format!("\"{}\" \"%1\"", executable.display())
        .encode_utf16()
        .chain(Some(0))
        .collect();
    write_registry_value(&command_key, PCWSTR::null(), &command)?;
    Ok(())
}

fn write_registry_value(key_path: &[u16], value_name: PCWSTR, value: &[u16]) -> Result<()> {
    let mut key = HKEY::default();
    let create = unsafe {
        RegCreateKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(key_path.as_ptr()),
            Some(0),
            PCWSTR::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_SET_VALUE,
            None,
            &mut key,
            None,
        )
    };
    registry_result(create)?;
    let bytes = unsafe { std::slice::from_raw_parts(value.as_ptr().cast(), value.len() * 2) };
    let write = unsafe { RegSetValueExW(key, value_name, Some(0), REG_SZ, Some(bytes)) };
    let _ = unsafe { RegCloseKey(key) };
    registry_result(write)
}

fn registry_result(code: WIN32_ERROR) -> Result<()> {
    if code.0 == 0 {
        Ok(())
    } else {
        Err(Error::new(
            HRESULT((0x80070000_u32 | code.0) as i32),
            format!("Windows registry operation failed with code {}.", code.0),
        ))
    }
}

pub fn refresh_shell_associations() {
    unsafe {
        windows::Win32::UI::Shell::SHChangeNotify(
            windows::Win32::UI::Shell::SHCNE_ASSOCCHANGED,
            windows::Win32::UI::Shell::SHCNF_IDLIST,
            None,
            None,
        );
    }
}
