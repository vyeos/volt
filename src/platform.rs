//! What is Windows-specific outside the hardware: restoring a maximized
//! window. Windows takes the app icon from the executable (see `build.rs`).

/// F11: maximizes the window, or puts a maximized window back to the size it had.
pub fn toggle_maximize(window: &mut gpui::Window) {
    #[cfg(windows)]
    if window.is_maximized() {
        // GPUI's zoom only maximizes on Windows; restoring is the system's own call.
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};
        use windows::Win32::Foundation::HWND;
        use windows::Win32::UI::WindowsAndMessaging::{SW_RESTORE, ShowWindowAsync};
        if let Ok(handle) = HasWindowHandle::window_handle(window)
            && let RawWindowHandle::Win32(h) = handle.as_raw()
        {
            unsafe {
                let _ = ShowWindowAsync(HWND(h.hwnd.get() as *mut _), SW_RESTORE);
            }
            return;
        }
    }
    window.zoom_window();
}

/// Lets a release build (a GUI app, with no console of its own) print into
/// the terminal it was started from, for `volt --probe`. When the output is
/// piped or redirected the handles are inherited and this changes nothing.
pub fn attach_console() {
    #[cfg(windows)]
    {
        use windows::Win32::System::Console::{ATTACH_PARENT_PROCESS, AttachConsole};
        // SAFETY: no arguments to get wrong; failing (no parent console) is fine.
        let _ = unsafe { AttachConsole(ATTACH_PARENT_PROCESS) };
    }
}
