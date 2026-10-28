//! Native window access shared by application, input and preference adapters.
use myth::app::Window;

pub(crate) fn native_window(window: &dyn Window) -> &winit::window::Window {
    window.as_any().downcast_ref().expect("Myth winit window")
}

/// The shell reads the EXE's ICO resource, while native windows need their own
/// small and large icons. Cache decoded pixels across any window recreation.
pub(crate) fn install_application_icon(window: &dyn Window) {
    use std::sync::OnceLock;
    use winit::window::Icon;

    static PIXELS: OnceLock<(Vec<u8>, Vec<u8>)> = OnceLock::new();
    let (small, large) = PIXELS.get_or_init(|| {
        let image = image::load_from_memory_with_format(
            include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/resources/app-icon.png"
            )),
            image::ImageFormat::Png,
        )
        .expect("embedded application icon must decode");
        let sized = |size| {
            let rgba = image
                .resize_exact(size, size, image::imageops::FilterType::Lanczos3)
                .into_rgba8();
            rgba.into_raw()
        };
        (sized(32), sized(256))
    });
    let window = native_window(window);
    window.set_window_icon(Some(
        Icon::from_rgba(small.clone(), 32, 32)
            .expect("embedded application icon dimensions must match"),
    ));
    #[cfg(target_os = "windows")]
    {
        use winit::platform::windows::WindowExtWindows;
        window.set_taskbar_icon(Some(
            Icon::from_rgba(large.clone(), 256, 256)
                .expect("embedded taskbar icon dimensions must match"),
        ));
    }
    #[cfg(not(target_os = "windows"))]
    let _ = large;
}
