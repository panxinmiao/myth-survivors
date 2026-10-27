//! Native window access shared by application, input and preference adapters.
use myth::app::Window;

pub(crate) fn native_window(window: &dyn Window) -> &winit::window::Window {
    window.as_any().downcast_ref().expect("Myth winit window")
}
