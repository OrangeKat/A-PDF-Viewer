//! Minimal Win32 calls for the custom titlebar.
//!
//! gpui's portable hooks aren't sufficient here: `start_window_move()` is an
//! empty default on Windows (dragging silently does nothing) and `zoom()`
//! only maximizes, never restores. These helpers drive the platform
//! directly, targeting the foreground window (the one that was just
//! clicked, which includes the presentation window when it is in front).

/// Starts the native caption drag loop (the same one a real titlebar gets).
#[cfg(windows)]
pub fn start_drag() {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::ReleaseCapture;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetForegroundWindow, HTCAPTION, SendMessageW, WM_NCLBUTTONDOWN,
    };
    unsafe {
        let hwnd = GetForegroundWindow();
        let _ = ReleaseCapture();
        SendMessageW(hwnd, WM_NCLBUTTONDOWN, HTCAPTION as usize, 0);
    }
}

/// Maximizes the window, or restores it when it is already maximized.
#[cfg(windows)]
pub fn toggle_maximize() {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetForegroundWindow, IsZoomed, SC_MAXIMIZE, SC_RESTORE, SendMessageW, WM_SYSCOMMAND,
    };
    unsafe {
        let hwnd = GetForegroundWindow();
        let command = if IsZoomed(hwnd) != 0 {
            SC_RESTORE
        } else {
            SC_MAXIMIZE
        };
        SendMessageW(hwnd, WM_SYSCOMMAND, command as usize, 0);
    }
}
