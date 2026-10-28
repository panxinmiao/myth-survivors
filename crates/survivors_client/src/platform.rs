//! Native window access shared by application, input and preference adapters.
use myth::app::Window;

pub(crate) fn native_window(window: &dyn Window) -> &winit::window::Window {
    window.as_any().downcast_ref().expect("Myth winit window")
}

/// Assign the game its own taskbar identity before any native window appears.
/// Console/PowerShell launchers must not decide the game's Shell grouping.
pub(crate) fn configure_application_identity() -> anyhow::Result<()> {
    #[cfg(target_os = "windows")]
    {
        use windows_sys::Win32::UI::Shell::SetCurrentProcessExplicitAppUserModelID;

        const APP_ID: &str = "Myth.Survivors";
        let wide: Vec<u16> = APP_ID.encode_utf16().chain(Some(0)).collect();
        // SAFETY: NUL-terminated UTF-16 remains alive for the synchronous call.
        let result = unsafe { SetCurrentProcessExplicitAppUserModelID(wide.as_ptr()) };
        anyhow::ensure!(
            result >= 0,
            "Cannot assign Windows application identity (HRESULT {result:#010x})"
        );
        println!(
            "application_identity={}",
            serde_json::json!({"app_id":APP_ID,"scope":"process","configured":true})
        );
    }
    Ok(())
}

/// Supply both icons before native creation. Myth suppresses winit's early
/// AddTab until creation has installed them, then registers and shows the HWND.
#[cfg(target_os = "windows")]
pub(crate) fn configure_application_window(app: myth::App) -> myth::App {
    use winit::{dpi::PhysicalSize, platform::windows::IconExtWindows, window::Icon};

    let app = app.with_window_icon(Some(
        Icon::from_resource(1, Some(PhysicalSize::new(32, 32)))
            .expect("embedded caption icon group 1 must load"),
    ));
    let app = app.with_taskbar_icon(Some(
        Icon::from_resource(1, Some(PhysicalSize::new(256, 256)))
            .expect("embedded taskbar icon group 1 must load"),
    ));
    println!("application_icon_configuration={{\"stage\":\"before-first-taskbar-registration\",\"source\":\"exe-resource-group-1\"}}");
    app
}

#[cfg(target_os = "windows")]
pub(crate) fn log_application_icon_readback(window: &dyn Window) {
    use windows_sys::Win32::{
        Foundation::HWND,
        Graphics::Gdi::{DeleteObject, GetObjectW, BITMAP},
        UI::WindowsAndMessaging::{
            GetIconInfo, SendMessageW, HICON, ICONINFO, ICON_BIG, ICON_SMALL, WM_GETICON,
        },
    };
    use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};

    let window = native_window(window);
    let Ok(handle) = window.window_handle() else {
        println!("application_window_icon={{\"installed\":false,\"error\":\"window handle unavailable\"}}");
        return;
    };
    let RawWindowHandle::Win32(handle) = handle.as_raw() else {
        return;
    };
    let hwnd = handle.hwnd.get() as HWND;
    let inspect = |kind: u32| {
        // SAFETY: this is the application's own HWND, on its window thread.
        // winit installed both icons during creation, before initial visibility.
        let icon = unsafe { SendMessageW(hwnd, WM_GETICON, kind as usize, 0) } as HICON;
        let mut info = ICONINFO::default();
        let mut bitmap = BITMAP::default();
        let mut dimensions = None;
        if !icon.is_null() && unsafe { GetIconInfo(icon, &mut info) } != 0 {
            // GetIconInfo returns owned bitmap copies; the HICON remains owned by winit.
            let copied = unsafe {
                GetObjectW(
                    info.hbmColor,
                    std::mem::size_of::<BITMAP>() as i32,
                    (&mut bitmap as *mut BITMAP).cast(),
                )
            };
            if copied != 0 {
                dimensions = Some([bitmap.bmWidth, bitmap.bmHeight]);
            }
            unsafe {
                if !info.hbmMask.is_null() {
                    DeleteObject(info.hbmMask);
                }
                if !info.hbmColor.is_null() {
                    DeleteObject(info.hbmColor);
                }
            }
        }
        (icon as usize, dimensions)
    };
    let (small, small_size) = inspect(ICON_SMALL);
    let (big, big_size) = inspect(ICON_BIG);
    println!(
        "application_window_icon={}",
        serde_json::json!({
            "source":"exe-resource-group-1",
            "configured_at":"window-creation",
            "hwnd":format!("{:#x}",hwnd as usize),
            "small":{"handle":format!("{small:#x}"),"size":small_size},
            "big":{"handle":format!("{big:#x}"),"size":big_size},
            "installed":small_size==Some([32,32]) && big_size==Some([256,256])
        })
    );
}

/// Other native platforms continue using the portable embedded PNG.
#[cfg(not(target_os = "windows"))]
pub(crate) fn configure_application_window(app: myth::App) -> myth::App {
    use winit::window::Icon;

    let image = image::load_from_memory_with_format(
        include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/resources/app-icon.png"
        )),
        image::ImageFormat::Png,
    )
    .expect("embedded application icon must decode")
    .into_rgba8();
    let (width, height) = image.dimensions();
    app.with_window_icon(Some(
        Icon::from_rgba(image.into_raw(), width, height)
            .expect("embedded application icon dimensions must match"),
    ))
}

#[cfg(not(target_os = "windows"))]
pub(crate) fn log_application_icon_readback(_window: &dyn Window) {}
