//! Optional read-only functional input witness; ordinary runs install no callback.
use wasm_bindgen::{JsCast, JsValue};

thread_local! {
    static OBSERVER: Option<js_sys::Function> = web_sys::window()
        .and_then(|window| js_sys::Reflect::get(&window, &JsValue::from_str("__myth_source_input_observe")).ok())
        .and_then(|value| value.dyn_into().ok());
}

pub(crate) fn observe(
    phase: survivors_core::Phase,
    map_loading: bool,
    looking: bool,
    captured: bool,
    drag_pixels: [f32; 2],
    yaw: f32,
    handoff: (bool, Option<f32>, f32),
) {
    OBSERVER.with(|observer| {
        let Some(observer) = observer else { return };
        let text = serde_json::json!({
            "phase": format!("{phase:?}"),
            "map_loading": map_loading,
            "looking": looking,
            "captured": captured,
            "drag_pixels": drag_pixels,
            "yaw": yaw,
            "handoff_edge": handoff.0,
            "handoff_pitch": handoff.1,
            "camera_movement_pitch": handoff.2,
        })
        .to_string();
        if let Ok(value) = js_sys::JSON::parse(&text) {
            let _ = observer.call1(&JsValue::NULL, &value);
        }
    });
}
