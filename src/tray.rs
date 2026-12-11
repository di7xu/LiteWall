use crate::config::{Config, ScalingMode};
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_SETVERSION,
    NOTIFYICONDATAW, NOTIFYICON_VERSION_4,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CheckMenuItem, CreatePopupMenu, DestroyMenu, GetCursorPos, LoadIconW,
    PostMessageW, SetForegroundWindow, TrackPopupMenu, IDI_APPLICATION, MF_BYCOMMAND, MF_CHECKED,
    MF_POPUP, MF_SEPARATOR, MF_STRING, MF_UNCHECKED, TPM_RETURNCMD, TPM_RIGHTBUTTON,
};

pub const WM_TRAY: u32 = 0x8000 + 20;
pub const SELECT_VIDEO: u32 = 1001;
pub const PLAY_PAUSE: u32 = 1002;
pub const MUTE: u32 = 1003;
pub const VOLUME_DOWN: u32 = 1004;
pub const VOLUME_UP: u32 = 1005;
pub const SCALE_FILL: u32 = 1010;
pub const SCALE_FIT: u32 = 1011;
pub const SCALE_STRETCH: u32 = 1012;
pub const PAUSE_FULLSCREEN: u32 = 1020;
pub const PAUSE_MAXIMIZED: u32 = 1021;
pub const PAUSE_BATTERY: u32 = 1022;
pub const STARTUP: u32 = 1023;
pub const SHELL_VERB: u32 = 1024;
pub const EXIT: u32 = 1099;

pub fn add_icon(window: HWND) -> windows::core::Result<()> {
    let icon = unsafe { LoadIconW(None, IDI_APPLICATION)? };
    let mut data = NOTIFYICONDATAW::default();
    data.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
    data.hWnd = window;
    data.uID = 1;
    data.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
    data.uCallbackMessage = WM_TRAY;
    data.hIcon = icon;
    let tip = "Native Video Wallpaper".encode_utf16().collect::<Vec<_>>();
    data.szTip[..tip.len()].copy_from_slice(&tip);
    if !unsafe { Shell_NotifyIconW(NIM_ADD, &data) }.as_bool() {
        return Err(windows::core::Error::from_win32());
    }
    data.Anonymous.uVersion = NOTIFYICON_VERSION_4;
    if !unsafe { Shell_NotifyIconW(NIM_SETVERSION, &data) }.as_bool() {
        crate::config::log("The shell did not accept the notification icon version 4.");
    }
    Ok(())
}

pub fn remove_icon(window: HWND) {
    let mut data = NOTIFYICONDATAW::default();
    data.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
    data.hWnd = window;
    data.uID = 1;
    unsafe {
        let _ = Shell_NotifyIconW(NIM_DELETE, &data);
    }
}

pub fn show_menu(
    window: HWND,
    config: &Config,
    user_paused: bool,
) -> windows::core::Result<Option<u32>> {
    unsafe {
        let menu = CreatePopupMenu()?;
        let scaling = match CreatePopupMenu() {
            Ok(menu) => menu,
            Err(error) => {
                let _ = DestroyMenu(menu);
                return Err(error);
            }
        };

        let append = |target, command, label: &str| {
            let text = label.encode_utf16().chain(Some(0)).collect::<Vec<_>>();
            let _ = AppendMenuW(
                target,
                MF_STRING,
                command as usize,
                PCWSTR::from_raw(text.as_ptr()),
            );
        };
        append(menu, SELECT_VIDEO, "Select Video...");
        append(menu, PLAY_PAUSE, if user_paused { "Play" } else { "Pause" });
        append(
            menu,
            MUTE,
            if config.muted {
                "Audio: Muted"
            } else {
                "Audio: On"
            },
        );
        append(menu, VOLUME_DOWN, "Volume -");
        append(menu, VOLUME_UP, "Volume +");
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);

        append(scaling, SCALE_FILL, "Fill");
        append(scaling, SCALE_FIT, "Fit");
        append(scaling, SCALE_STRETCH, "Stretch");
        check(scaling, SCALE_FILL, config.scaling == ScalingMode::Fill);
        check(scaling, SCALE_FIT, config.scaling == ScalingMode::Fit);
        check(
            scaling,
            SCALE_STRETCH,
            config.scaling == ScalingMode::Stretch,
        );
        let _ = AppendMenuW(
            menu,
            MF_POPUP | MF_STRING,
            scaling.0 as usize,
            w!("Scaling"),
        );

        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
        append(menu, PAUSE_FULLSCREEN, "Pause on Fullscreen");
        append(menu, PAUSE_MAXIMIZED, "Pause on Maximized Windows");
        append(menu, PAUSE_BATTERY, "Pause on Battery");
        append(menu, STARTUP, "Start with Windows");
        append(menu, SHELL_VERB, "Set as Wallpaper on .mp4");
        check(menu, PAUSE_FULLSCREEN, config.pause_on_fullscreen);
        check(menu, PAUSE_MAXIMIZED, config.pause_on_maximized);
        check(menu, PAUSE_BATTERY, config.pause_on_battery);
        check(menu, STARTUP, config.start_with_windows);
        check(menu, SHELL_VERB, config.shell_verb_enabled);
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
        append(menu, EXIT, "Exit");

        let mut point = POINT::default();
        if let Err(error) = GetCursorPos(&mut point) {
            let _ = DestroyMenu(menu);
            return Err(error);
        }
        let _ = SetForegroundWindow(window);
        let selected = TrackPopupMenu(
            menu,
            TPM_RETURNCMD | TPM_RIGHTBUTTON,
            point.x,
            point.y,
            Some(0),
            window,
            None,
        );
        let _ = PostMessageW(Some(window), 0, Default::default(), Default::default());
        let _ = DestroyMenu(menu);
        if selected.0 == 0 {
            Ok(None)
        } else {
            Ok(Some(selected.0 as u32))
        }
    }
}

unsafe fn check(menu: windows::Win32::UI::WindowsAndMessaging::HMENU, item: u32, checked: bool) {
    CheckMenuItem(
        menu,
        item,
        MF_BYCOMMAND.0
            | if checked {
                MF_CHECKED.0
            } else {
                MF_UNCHECKED.0
            },
    );
}
