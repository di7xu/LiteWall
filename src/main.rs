#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod config;
mod desktop;
mod media;
mod system;
mod tray;

use std::ffi::OsString;
use windows::core::{w, HSTRING};
use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR, MB_OK};

fn main() {
    let args: Vec<OsString> = std::env::args_os().collect();
    let requested_path = args.get(1).map(|arg| arg.as_os_str().to_os_string());
    if let Err(error) = app::run(requested_path) {
        let message = HSTRING::from(error.to_string());
        unsafe {
            MessageBoxW(
                None,
                &message,
                w!("Native Video Wallpaper"),
                MB_OK | MB_ICONERROR,
            );
        }
        std::process::exit(error.code().0);
    }
}
