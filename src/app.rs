use crate::config::{self, Config, ScalingMode};
use crate::desktop;
use crate::media::MediaEnginePlayer;
use crate::system;
use crate::tray;
use std::ffi::OsString;
use std::mem::size_of;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use windows::core::{w, Error, Result, HRESULT, PCWSTR, PWSTR};
use windows::Win32::Foundation::{
    CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, ERROR_CANCELLED, HANDLE, HWND, LPARAM,
    LRESULT, WPARAM,
};
use windows::Win32::Graphics::Gdi::{
    InvalidateRect, RedrawWindow, RDW_ALLCHILDREN, RDW_INVALIDATE, RDW_UPDATENOW,
};
use windows::Win32::Media::MediaFoundation::{MFShutdown, MFStartup, MFSTARTUP_FULL, MF_VERSION};
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED};
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::RemoteDesktop::{
    WTSRegisterSessionNotification, WTSUnRegisterSessionNotification, NOTIFY_FOR_THIS_SESSION,
};
use windows::Win32::System::Threading::{
    CreateMutexW, GetCurrentProcess, ReleaseMutex, SetPriorityClass, Sleep,
    BELOW_NORMAL_PRIORITY_CLASS,
};
use windows::Win32::UI::Controls::Dialogs::{
    CommDlgExtendedError, GetOpenFileNameW, OFN_EXPLORER, OFN_FILEMUSTEXIST, OFN_NOCHANGEDIR,
    OFN_PATHMUSTEXIST, OPENFILENAMEW,
};
use windows::Win32::UI::HiDpi::{
    SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW,
    GetWindowLongPtrW, IsWindow, KillTimer, PostQuitMessage, RegisterClassExW,
    RegisterWindowMessageW, SetTimer, SetWindowLongPtrW, TranslateMessage, CREATESTRUCTW,
    GWLP_USERDATA, PBT_APMPOWERSTATUSCHANGE, WM_CLOSE, WM_COMMAND, WM_COPYDATA, WM_DESTROY,
    WM_DISPLAYCHANGE, WM_DPICHANGED, WM_NCCREATE, WM_POWERBROADCAST, WM_TIMER,
    WM_WTSSESSION_CHANGE, WNDCLASSEXW, WS_EX_TOOLWINDOW, WS_POPUP,
};
use windows::Win32::UI::WindowsAndMessaging::{
    MessageBoxW, MB_ICONERROR, MB_ICONINFORMATION, MB_OK,
};

const WINDOW_CLASS: windows::core::PCWSTR = w!("NativeVideoWallpaper.MainWindow");
const WINDOW_TITLE: windows::core::PCWSTR = w!("Native Video Wallpaper");
const MUTEX_NAME: windows::core::PCWSTR = w!("Global\\NativeVideoWallpaper_Mutex");
const MONITOR_TIMER_ID: usize = 2;
const WTS_SESSION_LOCK_REASON: usize = 0x7;
const WTS_SESSION_UNLOCK_REASON: usize = 0x8;
const APP_TRAY_MESSAGE: u32 = tray::WM_TRAY;
const APP_COPYDATA_ID: usize = 1;

struct RuntimeGuard {
    mf_started: bool,
    com_started: bool,
}

impl Drop for RuntimeGuard {
    fn drop(&mut self) {
        unsafe {
            if self.mf_started {
                let _ = MFShutdown();
            }
            if self.com_started {
                CoUninitialize();
            }
        }
    }
}

struct MutexGuard(HANDLE);

impl Drop for MutexGuard {
    fn drop(&mut self) {
        unsafe {
            let _ = ReleaseMutex(self.0);
            let _ = CloseHandle(self.0);
        }
    }
}

struct App {
    instance: windows::Win32::Foundation::HINSTANCE,
    main_window: HWND,
    wallpaper_window: HWND,
    taskbar_created: u32,
    config: Config,
    player: Option<MediaEnginePlayer>,
    tray_added: bool,
    user_paused: bool,
    session_locked: bool,
    auto_paused: bool,
    desired_paused: Option<bool>,
}

pub fn run(requested_path: Option<OsString>) -> Result<()> {
    if requested_path
        .as_deref()
        .is_some_and(|path| path == "--help" || path == "/?")
    {
        unsafe {
            MessageBoxW(
                None,
                w!("Native Video Wallpaper [video-file]\n\nSupported: MP4, MKV, WEBM, MOV, WMV.\nUse the notification-area icon for settings."),
                w!("Native Video Wallpaper"),
                MB_OK | MB_ICONINFORMATION,
            );
        }
        return Ok(());
    }

    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2)?;
        SetPriorityClass(GetCurrentProcess(), BELOW_NORMAL_PRIORITY_CLASS)?;
    }

    let mutex = unsafe { CreateMutexW(None, true, MUTEX_NAME)? };
    let mutex_guard = MutexGuard(mutex);
    if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        let path = requested_path.map(PathBuf::from);
        let accepted = send_to_existing_instance(path.as_deref());
        drop(mutex_guard);
        if !accepted {
            return Err(Error::new(
                HRESULT(0x80004005_u32 as i32),
                "The running wallpaper instance did not accept the requested file",
            ));
        }
        return Ok(());
    }

    let mut runtime = RuntimeGuard {
        mf_started: false,
        com_started: false,
    };
    let com_result = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    com_result.ok()?;
    runtime.com_started = true;
    unsafe { MFStartup(MF_VERSION, MFSTARTUP_FULL)? };
    runtime.mf_started = true;

    let config = config::load()?;
    let requested_path = requested_path.map(PathBuf::from);
    let instance = unsafe { windows::Win32::System::LibraryLoader::GetModuleHandleW(None)? }.into();
    let mut app = Box::new(App {
        instance,
        main_window: HWND::default(),
        wallpaper_window: HWND::default(),
        taskbar_created: 0,
        config,
        player: None,
        tray_added: false,
        user_paused: false,
        session_locked: false,
        auto_paused: false,
        desired_paused: None,
    });

    app.create_windows()?;
    let selected_path = match app.choose_initial_video(requested_path.as_deref()) {
        Ok(path) => path,
        Err(error) if error.code().0 as u32 == ERROR_CANCELLED.0 => {
            app.shutdown();
            drop(runtime);
            drop(mutex_guard);
            return Ok(());
        }
        Err(error) => {
            app.shutdown();
            return Err(error);
        }
    };
    desktop::attach(app.wallpaper_window)?;
    app.player = Some(MediaEnginePlayer::new(app.wallpaper_window, &app.config)?);
    app.open_video(&selected_path)?;
    app.taskbar_created = unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) };

    if unsafe { WTSRegisterSessionNotification(app.main_window, NOTIFY_FOR_THIS_SESSION) }.is_err()
    {
        config::log("Workstation lock notifications could not be registered.");
    }
    if unsafe { SetTimer(Some(app.main_window), MONITOR_TIMER_ID, 1000, None) } == 0 {
        app.shutdown();
        return Err(Error::from_win32());
    }
    tray::add_icon(app.main_window)?;
    app.tray_added = true;
    app.update_pause_state();

    let result = app.message_loop();
    app.shutdown();
    drop(runtime);
    drop(mutex_guard);
    result
}

impl App {
    fn create_windows(&mut self) -> Result<()> {
        let class = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(window_proc),
            hInstance: self.instance,
            lpszClassName: WINDOW_CLASS,
            ..Default::default()
        };
        let registered = unsafe { RegisterClassExW(&class) };
        if registered == 0 {
            let error = unsafe { GetLastError() };
            if error.0 != 1410 {
                return Err(Error::from_win32());
            }
        }

        let app_pointer = self as *mut App as *const std::ffi::c_void;
        self.main_window = unsafe {
            CreateWindowExW(
                WS_EX_TOOLWINDOW,
                WINDOW_CLASS,
                WINDOW_TITLE,
                WS_POPUP,
                0,
                0,
                0,
                0,
                None,
                None,
                Some(self.instance),
                Some(app_pointer),
            )?
        };
        self.wallpaper_window = unsafe {
            CreateWindowExW(
                WS_EX_TOOLWINDOW,
                WINDOW_CLASS,
                w!("NativeVideoWallpaperSurface"),
                WS_POPUP,
                0,
                0,
                1,
                1,
                None,
                None,
                Some(self.instance),
                Some(app_pointer),
            )?
        };
        Ok(())
    }

    fn choose_initial_video(&mut self, requested: Option<&Path>) -> Result<PathBuf> {
        if let Some(path) = requested {
            return validate_video(path);
        }
        if !self.config.video_path.is_empty() {
            let saved = PathBuf::from(&self.config.video_path);
            if let Ok(path) = validate_video(&saved) {
                return Ok(path);
            }
        }
        self.select_video()
    }

    fn open_video(&mut self, path: &Path) -> Result<()> {
        let path = validate_video(path)?;
        self.player
            .as_mut()
            .ok_or_else(Error::from_win32)?
            .open(&path)?;
        self.config.video_path = path.to_string_lossy().into_owned();
        config::save(&self.config)?;
        Ok(())
    }

    fn select_video(&mut self) -> Result<PathBuf> {
        let filter = multi_string(&[
            "Video files (*.mp4;*.mkv;*.webm;*.mov;*.wmv)",
            "*.mp4;*.mkv;*.webm;*.mov;*.wmv",
            "All files",
            "*.*",
        ]);
        let title = wide("Select a video wallpaper");
        let mut path = vec![0u16; 32768];
        if !self.config.video_path.is_empty() {
            let saved: Vec<u16> = self.config.video_path.encode_utf16().collect();
            let count = saved.len().min(path.len().saturating_sub(1));
            path[..count].copy_from_slice(&saved[..count]);
        }
        let mut dialog = OPENFILENAMEW {
            lStructSize: size_of::<OPENFILENAMEW>() as u32,
            hwndOwner: self.main_window,
            lpstrFilter: PCWSTR(filter.as_ptr()),
            lpstrFile: PWSTR(path.as_mut_ptr()),
            nMaxFile: path.len() as u32,
            lpstrTitle: PCWSTR(title.as_ptr()),
            Flags: OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_EXPLORER | OFN_NOCHANGEDIR,
            ..Default::default()
        };
        if !unsafe { GetOpenFileNameW(&mut dialog) }.as_bool() {
            let code = unsafe { CommDlgExtendedError() }.0;
            if code == 0 {
                return Err(Error::new(
                    HRESULT(0x800704C7_u32 as i32),
                    "Video selection was cancelled",
                ));
            }
            return Err(Error::new(
                HRESULT((0x80070000_u32 | code) as i32),
                "The Windows file picker could not be opened",
            ));
        }
        let end = path
            .iter()
            .position(|unit| *unit == 0)
            .unwrap_or(path.len());
        let selected = PathBuf::from(OsString::from_wide(&path[..end]));
        validate_video(&selected)
    }

    fn message_loop(&mut self) -> Result<()> {
        let mut message = windows::Win32::UI::WindowsAndMessaging::MSG::default();
        loop {
            let result = unsafe { GetMessageW(&mut message, None, 0, 0) };
            if result.0 == -1 {
                return Err(Error::from_win32());
            }
            if result.0 == 0 {
                return Ok(());
            }
            unsafe {
                let _ = TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
    }

    fn handle_message(
        &mut self,
        window: HWND,
        message: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        if self.taskbar_created != 0 && message == self.taskbar_created {
            if window == self.main_window {
                if let Err(error) = tray::add_icon(self.main_window) {
                    config::log(&format!("Could not restore the tray icon: {error}"));
                } else {
                    self.tray_added = true;
                }
                self.reattach_wallpaper();
            }
            if window == self.wallpaper_window {
                self.reattach_wallpaper();
            }
            return LRESULT(0);
        }

        if window == self.wallpaper_window {
            match message {
                WM_TIMER => {
                    if let Some(player) = self.player.as_mut() {
                        if let Err(error) = player.render() {
                            config::log(&format!("Video frame render failed: {error}"));
                        }
                    }
                    return LRESULT(0);
                }
                WM_DISPLAYCHANGE | WM_DPICHANGED => {
                    self.reattach_wallpaper();
                    return LRESULT(0);
                }
                WM_CLOSE => {
                    if let Err(error) = unsafe { DestroyWindow(window) } {
                        config::log(&format!("Could not destroy the wallpaper window: {error}"));
                    }
                    return LRESULT(0);
                }
                _ => {}
            }
        }

        if window == self.main_window {
            match message {
                APP_TRAY_MESSAGE => {
                    let event = lparam.0 as u32 & 0xFFFF;
                    if matches!(event, 0x0202 | 0x0205 | 0x0204 | 0x007B | 0x0400) {
                        self.show_tray_menu();
                    }
                    return LRESULT(0);
                }
                WM_COMMAND => {
                    self.execute_menu_command((wparam.0 & 0xFFFF) as u32);
                    return LRESULT(0);
                }
                WM_COPYDATA => {
                    return LRESULT(if self.receive_video_path(lparam) {
                        1
                    } else {
                        0
                    });
                }
                WM_TIMER if wparam.0 == MONITOR_TIMER_ID => {
                    self.update_pause_state();
                    return LRESULT(0);
                }
                WM_WTSSESSION_CHANGE => {
                    if wparam.0 == WTS_SESSION_LOCK_REASON {
                        self.session_locked = true;
                    } else if wparam.0 == WTS_SESSION_UNLOCK_REASON {
                        self.session_locked = false;
                    }
                    self.update_pause_state();
                    return LRESULT(0);
                }
                WM_POWERBROADCAST if wparam.0 as u32 == PBT_APMPOWERSTATUSCHANGE => {
                    self.update_pause_state();
                    return LRESULT(1);
                }
                WM_DISPLAYCHANGE => {
                    self.reattach_wallpaper();
                    return LRESULT(0);
                }
                WM_CLOSE => {
                    unsafe { PostQuitMessage(0) };
                    return LRESULT(0);
                }
                WM_DESTROY => {
                    unsafe { PostQuitMessage(0) };
                    return LRESULT(0);
                }
                _ => {}
            }
        }
        unsafe { DefWindowProcW(window, message, wparam, lparam) }
    }

    fn show_tray_menu(&mut self) {
        match tray::show_menu(self.main_window, &self.config, self.user_paused) {
            Ok(Some(command)) => self.execute_menu_command(command),
            Ok(None) => {}
            Err(error) => self.show_error("Open tray menu", &error),
        }
    }

    fn execute_menu_command(&mut self, command: u32) {
        match command {
            tray::SELECT_VIDEO => match self.select_video() {
                Ok(path) => self.apply_selected_video(&path),
                Err(error) if error.code().0 as u32 == ERROR_CANCELLED.0 => {}
                Err(error) => self.show_error("Select video", &error),
            },
            tray::PLAY_PAUSE => {
                self.user_paused = !self.user_paused;
                self.update_pause_state();
            }
            tray::MUTE => {
                let muted = !self.config.muted;
                if let Some(player) = self.player.as_mut() {
                    match player.set_muted(muted) {
                        Ok(()) => {
                            self.config.muted = muted;
                            self.save_preferences();
                        }
                        Err(error) => self.show_error("Change audio setting", &error),
                    }
                }
            }
            tray::VOLUME_DOWN | tray::VOLUME_UP => {
                let delta = if command == tray::VOLUME_UP {
                    0.1
                } else {
                    -0.1
                };
                let volume = (self.config.volume + delta).clamp(0.0, 1.0);
                if let Some(player) = self.player.as_mut() {
                    match player.set_volume(volume) {
                        Ok(()) => {
                            self.config.volume = volume;
                            if command == tray::VOLUME_UP && self.config.muted {
                                self.config.muted = false;
                                if let Err(error) = player.set_muted(false) {
                                    self.show_error("Enable audio", &error);
                                }
                            }
                            self.save_preferences();
                        }
                        Err(error) => self.show_error("Change audio volume", &error),
                    }
                }
            }
            tray::SCALE_FILL | tray::SCALE_FIT | tray::SCALE_STRETCH => {
                let mode = match command {
                    tray::SCALE_FIT => ScalingMode::Fit,
                    tray::SCALE_STRETCH => ScalingMode::Stretch,
                    _ => ScalingMode::Fill,
                };
                if let Some(player) = self.player.as_mut() {
                    player.set_scaling(mode);
                }
                self.config.scaling = mode;
                self.save_preferences();
            }
            tray::PAUSE_FULLSCREEN => {
                self.config.pause_on_fullscreen = !self.config.pause_on_fullscreen;
                self.save_preferences();
                self.update_pause_state();
            }
            tray::PAUSE_MAXIMIZED => {
                self.config.pause_on_maximized = !self.config.pause_on_maximized;
                self.save_preferences();
                self.update_pause_state();
            }
            tray::PAUSE_BATTERY => {
                self.config.pause_on_battery = !self.config.pause_on_battery;
                self.save_preferences();
                self.update_pause_state();
            }
            tray::STARTUP => {
                let enabled = !self.config.start_with_windows;
                match system::set_startup(enabled) {
                    Ok(()) => {
                        self.config.start_with_windows = enabled;
                        self.save_preferences();
                    }
                    Err(error) => self.show_error("Update startup setting", &error),
                }
            }
            tray::SHELL_VERB => {
                let enabled = !self.config.shell_verb_enabled;
                match system::set_shell_verb(enabled) {
                    Ok(()) => {
                        self.config.shell_verb_enabled = enabled;
                        system::refresh_shell_associations();
                        self.save_preferences();
                    }
                    Err(error) => self.show_error("Update Explorer context menu", &error),
                }
            }
            tray::EXIT => unsafe { PostQuitMessage(0) },
            _ => {}
        }
    }

    fn apply_selected_video(&mut self, path: &Path) {
        if let Err(error) = self.open_video(path) {
            self.show_error("Open video", &error);
        }
    }

    fn update_pause_state(&mut self) {
        let fullscreen = (self.config.pause_on_fullscreen
            && system::is_true_fullscreen_foreground())
            || (self.config.pause_on_maximized && system::is_maximized_foreground());
        let battery = self.config.pause_on_battery && system::power_requires_pause();
        self.auto_paused = self.session_locked || fullscreen || battery;
        let desired = self.user_paused || self.auto_paused;
        if self.desired_paused != Some(desired) {
            if let Some(player) = self.player.as_mut() {
                if let Err(error) = player.set_paused(desired) {
                    config::log(&format!("Playback pause state change failed: {error}"));
                }
            }
            self.desired_paused = Some(desired);
        }
    }

    fn reattach_wallpaper(&mut self) {
        if let Err(error) = desktop::attach(self.wallpaper_window) {
            self.show_error("Reattach wallpaper to the desktop", &error);
            return;
        }
        if let Some(player) = self.player.as_ref() {
            if let Err(error) = player.resize() {
                config::log(&format!(
                    "Could not resize the wallpaper swap chain: {error}"
                ));
            }
        }
    }

    fn receive_video_path(&mut self, lparam: LPARAM) -> bool {
        if lparam.0 == 0 {
            return false;
        }
        let data = unsafe { &*(lparam.0 as *const COPYDATASTRUCT) };
        if data.dwData != APP_COPYDATA_ID
            || data.lpData.is_null()
            || data.cbData < 2
            || data.cbData > 65536
            || data.cbData % 2 != 0
        {
            return false;
        }
        let length = data.cbData as usize / 2;
        let units = unsafe { std::slice::from_raw_parts(data.lpData as *const u16, length) };
        if units.last() != Some(&0) {
            return false;
        }
        let path = PathBuf::from(OsString::from_wide(&units[..units.len() - 1]));
        match validate_video(&path) {
            Ok(path) => {
                self.apply_selected_video(&path);
                true
            }
            Err(error) => {
                self.show_error("Open the video sent by the second instance", &error);
                false
            }
        }
    }

    fn save_preferences(&self) {
        if let Err(error) = config::save(&self.config) {
            self.show_error("Save preferences", &error);
        }
    }

    fn show_error(&self, action: &str, error: &windows::core::Error) {
        config::log(&format!("{action}: {error}"));
        let message = wide(&format!("{action}: {error}"));
        unsafe {
            MessageBoxW(
                Some(self.main_window),
                PCWSTR(message.as_ptr()),
                w!("Native Video Wallpaper"),
                MB_OK | MB_ICONERROR,
            );
        }
    }

    fn shutdown(&mut self) {
        if self.tray_added {
            tray::remove_icon(self.main_window);
            self.tray_added = false;
        }
        if !self.main_window.0.is_null() {
            unsafe {
                let _ = WTSUnRegisterSessionNotification(self.main_window);
                let _ = KillTimer(Some(self.main_window), MONITOR_TIMER_ID);
            }
        }
        if let Some(player) = self.player.as_mut() {
            player.shutdown();
        }
        self.player = None;
        if !self.wallpaper_window.0.is_null()
            && unsafe { IsWindow(Some(self.wallpaper_window)) }.as_bool()
        {
            let parent = unsafe {
                windows::Win32::UI::WindowsAndMessaging::GetParent(self.wallpaper_window)
                    .unwrap_or_default()
            };
            unsafe {
                let _ = DestroyWindow(self.wallpaper_window);
                if !parent.0.is_null() {
                    let _ = InvalidateRect(Some(parent), None, true);
                    let _ = RedrawWindow(
                        Some(parent),
                        None,
                        None,
                        RDW_INVALIDATE | RDW_UPDATENOW | RDW_ALLCHILDREN,
                    );
                }
            }
            self.wallpaper_window = HWND::default();
        }
        if !self.main_window.0.is_null() && unsafe { IsWindow(Some(self.main_window)) }.as_bool() {
            unsafe {
                let _ = DestroyWindow(self.main_window);
            }
            self.main_window = HWND::default();
        }
    }
}

unsafe extern "system" fn window_proc(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if message == WM_NCCREATE {
        let create = &*(lparam.0 as *const CREATESTRUCTW);
        let app = create.lpCreateParams as *mut App;
        if !app.is_null() {
            SetWindowLongPtrW(window, GWLP_USERDATA, app as isize);
        }
    }
    let app = GetWindowLongPtrW(window, GWLP_USERDATA) as *mut App;
    if !app.is_null() {
        return (*app).handle_message(window, message, wparam, lparam);
    }
    DefWindowProcW(window, message, wparam, lparam)
}

fn validate_video(path: &Path) -> Result<PathBuf> {
    let extension = path
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    if !matches!(extension.as_str(), "mp4" | "mkv" | "webm" | "mov" | "wmv") {
        return Err(Error::new(
            HRESULT(0x80070057_u32 as i32),
            "Supported video extensions are MP4, MKV, WEBM, MOV, and WMV",
        ));
    }
    let canonical = std::fs::canonicalize(path).map_err(|error| {
        Error::new(
            HRESULT(0x80070002_u32 as i32),
            format!("The video file could not be opened: {error}"),
        )
    })?;
    if !canonical.is_file() {
        return Err(Error::new(
            HRESULT(0x80070057_u32 as i32),
            "The selected path is not a regular video file",
        ));
    }
    Ok(canonical)
}

fn send_to_existing_instance(path: Option<&Path>) -> bool {
    let mut window = HWND::default();
    for _ in 0..100 {
        window = unsafe {
            windows::Win32::UI::WindowsAndMessaging::FindWindowW(WINDOW_CLASS, WINDOW_TITLE)
                .unwrap_or_default()
        };
        if !window.0.is_null() {
            break;
        }
        unsafe { Sleep(50) };
    }
    if window.0.is_null() {
        return false;
    }
    let Some(path) = path else { return true };
    let path: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    let data = COPYDATASTRUCT {
        dwData: APP_COPYDATA_ID,
        cbData: (path.len() * 2) as u32,
        lpData: path.as_ptr() as *mut std::ffi::c_void,
    };
    let mut response = 0usize;
    let sent = unsafe {
        windows::Win32::UI::WindowsAndMessaging::SendMessageTimeoutW(
            window,
            WM_COPYDATA,
            WPARAM(0),
            LPARAM((&data as *const COPYDATASTRUCT) as isize),
            windows::Win32::UI::WindowsAndMessaging::SMTO_ABORTIFHUNG,
            5000,
            Some(&mut response),
        )
    };
    sent.0 != 0 && response != 0
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(Some(0)).collect()
}

fn multi_string(items: &[&str]) -> Vec<u16> {
    let mut result = Vec::new();
    for item in items {
        result.extend(item.encode_utf16());
        result.push(0);
    }
    result.push(0);
    result
}
