//! Install process-lifetime class icons before the window enters the taskbar.
use anyhow::{ensure, Result};
use std::ptr;
use windows_sys::Win32::{
    Foundation::{GetLastError, SetLastError},
    System::LibraryLoader::GetModuleHandleW,
    UI::WindowsAndMessaging::{
        LoadImageW, SetClassLongPtrW, GCLP_HICON, GCLP_HICONSM, HICON, IMAGE_ICON, LR_SHARED,
    },
};
use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};

pub(super) fn initialize(window: &winit::window::Window) -> Result<()> {
    let RawWindowHandle::Win32(handle) = window.window_handle()?.as_raw() else {
        unreachable!("Windows native window");
    };
    let hwnd = handle.hwnd.get() as _;
    for (slot, size) in [(GCLP_HICONSM, 32), (GCLP_HICON, 256)] {
        let icon = resource_icon(size)?;
        // These class references must outlive individual winit windows.
        // A previous NULL icon is valid, so distinguish it from API failure.
        unsafe { SetLastError(0) };
        let previous = unsafe { SetClassLongPtrW(hwnd, slot, icon as isize) };
        ensure!(
            previous != 0 || unsafe { GetLastError() } == 0,
            "SetClassLongPtrW({slot}) failed: {}",
            std::io::Error::last_os_error()
        );
    }
    Ok(())
}

fn resource_icon(size: i32) -> Result<HICON> {
    // LR_SHARED gives the class icon process lifetime; never DestroyIcon.
    let icon = unsafe {
        LoadImageW(
            GetModuleHandleW(ptr::null()),
            // MAKEINTRESOURCEW(1): a numeric resource ordinal, not an address.
            ptr::without_provenance::<u16>(1),
            IMAGE_ICON,
            size,
            size,
            LR_SHARED,
        )
    };
    ensure!(
        !icon.is_null(),
        "EXE icon group 1 could not load at {size}px"
    );
    Ok(icon)
}
