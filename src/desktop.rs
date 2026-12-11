use windows::core::{w, Error, Result, BOOL, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, POINT, RECT};
use windows::Win32::Graphics::Gdi::ScreenToClient;
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, FindWindowExW, FindWindowW, GetSystemMetrics, GetWindowLongPtrW,
    SendMessageTimeoutW, SetParent, SetWindowLongPtrW, SetWindowPos, GWL_EXSTYLE, GWL_STYLE,
    HWND_BOTTOM, SMTO_ABORTIFHUNG, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN,
    SM_YVIRTUALSCREEN, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_SHOWWINDOW, WS_CHILD, WS_CLIPSIBLINGS,
    WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT, WS_POPUP, WS_VISIBLE,
};

struct WorkerSearch {
    worker: HWND,
}

unsafe extern "system" fn find_worker(window: HWND, parameter: LPARAM) -> BOOL {
    let search = &mut *(parameter.0 as *mut WorkerSearch);
    if let Ok(_) = FindWindowExW(Some(window), None, w!("SHELLDLL_DefView"), PCWSTR::null()) {
        search.worker =
            FindWindowExW(None, Some(window), w!("WorkerW"), PCWSTR::null()).unwrap_or_default();
        return BOOL(0);
    }
    BOOL(1)
}

pub fn attach(wallpaper: HWND) -> Result<()> {
    let progman = unsafe { FindWindowW(w!("Progman"), PCWSTR::null())? };
    let mut response = 0usize;
    unsafe {
        SendMessageTimeoutW(
            progman,
            0x052C,
            windows::Win32::Foundation::WPARAM(0xD),
            LPARAM(1),
            SMTO_ABORTIFHUNG,
            1000,
            Some(&mut response),
        );
    }

    let direct_view =
        unsafe { FindWindowExW(Some(progman), None, w!("SHELLDLL_DefView"), PCWSTR::null()) };
    let (parent, insert_after) = match direct_view {
        Ok(view) => (progman, Some(view)),
        Err(_) => {
            let mut search = WorkerSearch {
                worker: HWND::default(),
            };
            unsafe {
                EnumWindows(
                    Some(find_worker),
                    LPARAM((&mut search as *mut WorkerSearch) as isize),
                )?;
            }
            if search.worker.0.is_null() {
                return Err(Error::new(
                    windows::core::HRESULT(0x80070490_u32 as i32),
                    "Explorer's WorkerW wallpaper host was not found",
                ));
            }
            (search.worker, Some(HWND_BOTTOM))
        }
    };

    unsafe {
        SetParent(wallpaper, Some(parent))?;
        let style = GetWindowLongPtrW(wallpaper, GWL_STYLE);
        let style = (style & !(WS_POPUP.0 as isize))
            | WS_CHILD.0 as isize
            | WS_VISIBLE.0 as isize
            | WS_CLIPSIBLINGS.0 as isize;
        SetWindowLongPtrW(wallpaper, GWL_STYLE, style);

        let ex_style = GetWindowLongPtrW(wallpaper, GWL_EXSTYLE)
            | WS_EX_TRANSPARENT.0 as isize
            | WS_EX_NOACTIVATE.0 as isize
            | WS_EX_TOOLWINDOW.0 as isize;
        SetWindowLongPtrW(wallpaper, GWL_EXSTYLE, ex_style);

        let virtual_rect = RECT {
            left: GetSystemMetrics(SM_XVIRTUALSCREEN),
            top: GetSystemMetrics(SM_YVIRTUALSCREEN),
            right: GetSystemMetrics(SM_XVIRTUALSCREEN) + GetSystemMetrics(SM_CXVIRTUALSCREEN),
            bottom: GetSystemMetrics(SM_YVIRTUALSCREEN) + GetSystemMetrics(SM_CYVIRTUALSCREEN),
        };
        let mut origin = POINT {
            x: virtual_rect.left,
            y: virtual_rect.top,
        };
        if !ScreenToClient(parent, &mut origin).as_bool() {
            return Err(Error::from_win32());
        }
        SetWindowPos(
            wallpaper,
            insert_after,
            origin.x,
            origin.y,
            (virtual_rect.right - virtual_rect.left).max(1),
            (virtual_rect.bottom - virtual_rect.top).max(1),
            SWP_NOACTIVATE | SWP_SHOWWINDOW | SWP_FRAMECHANGED,
        )?;
    }
    Ok(())
}
