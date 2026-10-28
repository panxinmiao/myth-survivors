//! Native window access shared by application, input and preference adapters.
use myth::app::Window;
#[cfg(target_os = "windows")]
mod windows_icon;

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
pub(crate) fn initialize_window_metadata(window: &dyn Window) {
    windows_icon::initialize(native_window(window)).expect("initialize native icon fallbacks");
}

#[cfg(target_os = "windows")]
pub(crate) fn log_application_icon_readback(window: &dyn Window, phase: &str) {
    windows_icon::record(native_window(window), phase);
}

pub(crate) fn verify_window_icon(directory: &std::path::Path) -> anyhow::Result<()> {
    #[cfg(target_os = "windows")]
    return windows_icon::verify(directory);
    #[cfg(not(target_os = "windows"))]
    anyhow::bail!(
        "Hidden Win32 icon verification is only available on Windows: {}",
        directory.display()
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
pub(crate) fn log_application_icon_readback(_window: &dyn Window, _phase: &str) {}

#[cfg(not(target_os = "windows"))]
pub(crate) fn initialize_window_metadata(_window: &dyn Window) {}
