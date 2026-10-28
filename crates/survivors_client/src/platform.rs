//! Native window access shared by application, input and preference adapters.
use myth::app::Window;
#[cfg(target_os = "windows")]
mod windows_icon;

/// Native workers and single-thread browser jobs share request/result contracts.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn spawn_cpu(name: &str, task: impl FnOnce() + Send + 'static) -> std::io::Result<()> {
    std::thread::Builder::new()
        .name(name.into())
        .spawn(task)
        .map(|_| ())
}

#[cfg(target_arch = "wasm32")]
pub(crate) fn spawn_cpu(_name: &str, task: impl FnOnce() + 'static) -> std::io::Result<()> {
    wasm_bindgen_futures::spawn_local(async move {
        // Let the loading overlay reach the compositor before synchronous decode.
        for _ in 0..2 {
            let promise = js_sys::Promise::new(&mut |resolve, _reject| {
                web_sys::window()
                    .expect("browser window")
                    .request_animation_frame(&resolve)
                    .expect("request animation frame");
            });
            let _ = wasm_bindgen_futures::JsFuture::from(promise).await;
        }
        task();
    });
    Ok(())
}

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
    app.with_taskbar_icon(Some(
        Icon::from_resource(1, Some(PhysicalSize::new(256, 256)))
            .expect("embedded taskbar icon group 1 must load"),
    ))
}

#[cfg(target_os = "windows")]
pub(crate) fn initialize_window_metadata(window: &dyn Window) {
    windows_icon::initialize(native_window(window)).expect("initialize native icon fallbacks");
}

/// Other native platforms continue using the portable embedded PNG.
#[cfg(all(not(target_os = "windows"), not(target_arch = "wasm32")))]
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
pub(crate) fn initialize_window_metadata(_window: &dyn Window) {}
