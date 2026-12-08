//! Minimal Win32 window controls for the custom titlebar.
//!
//! gpui's portable hooks are not sufficient on Windows: `start_window_move()`
//! is an empty default (dragging silently does nothing) and `zoom()` only
//! maximizes, never restores. These helpers drive the real HWND directly,
//! using the `raw-window-handle` handle exposed by gpui rather than guessing
//! from `GetForegroundWindow`.
//!
//! Everything here is a thin, best-effort wrapper: if the handle cannot be
//! resolved we fall back to the foreground window, and failures are ignored
//! because a window control that cannot act has nothing useful to report.

#[cfg(windows)]
use gpui::Window;
#[cfg(windows)]
use windows_sys::Win32::Foundation::HWND;
#[cfg(windows)]
use windows_sys::Win32::UI::Input::KeyboardAndMouse::ReleaseCapture;
#[cfg(windows)]
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetForegroundWindow, HTCAPTION, IsZoomed, SendMessageW, ShowWindowAsync, SW_MAXIMIZE,
    SW_MINIMIZE, SW_RESTORE, WM_NCLBUTTONDOWN,
};

/// Returns the HWND backing this gpui window, with a defensive fallback.
#[cfg(windows)]
fn hwnd(window: &Window) -> HWND {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};

    // Call the trait method explicitly: `Window` also has an inherent
    // `window_handle()` returning gpui's own handle type.
    if let Ok(handle) = HasWindowHandle::window_handle(window) {
        if let RawWindowHandle::Win32(win32) = handle.as_raw() {
            return win32.hwnd.get() as HWND;
        }
    }
    unsafe { GetForegroundWindow() }
}

/// Starts the native caption drag loop (the same one a real titlebar gets).
#[cfg(windows)]
pub fn start_drag(window: &Window) {
    let hwnd = hwnd(window);
    unsafe {
        let _ = ReleaseCapture();
        SendMessageW(hwnd, WM_NCLBUTTONDOWN, HTCAPTION as usize, 0);
    }
}

/// Minimizes the window.
#[cfg(windows)]
pub fn minimize(window: &Window) {
    let _ = unsafe { ShowWindowAsync(hwnd(window), SW_MINIMIZE) };
}

/// Maximizes the window, or restores it when it is already maximized.
#[cfg(windows)]
pub fn toggle_maximize(window: &Window) {
    let hwnd = hwnd(window);
    let command = if unsafe { IsZoomed(hwnd) } != 0 {
        SW_RESTORE
    } else {
        SW_MAXIMIZE
    };
    let _ = unsafe { ShowWindowAsync(hwnd, command) };
}
