//! Browser entry into the same Game, simulation and presentation as desktop.
use std::sync::OnceLock;
use wasm_bindgen::prelude::*;

pub(crate) static UI_FONT: OnceLock<Vec<u8>> = OnceLock::new();

/// Bootstrap/Worker Fetch results seed the synchronous format reader. Each
/// WASM instance owns a bounded cache; no gameplay or profile data is accepted.
#[wasm_bindgen]
pub fn install_asset_file(url: String, bytes: Vec<u8>) -> Result<(), JsValue> {
    if bytes.len() > 32 * 1024 * 1024 || !(url.starts_with("https://") || url.starts_with("http://")) {
        return Err(JsValue::from_str("Invalid browser asset cache entry"));
    }
    benilla_formats::install_cached_file(url, bytes);
    Ok(())
}

/// Both the native FrameXML rasterizer and egui consume these exact bytes.
/// Reject incomplete/malformed fonts before the first UI frame, rather than
/// silently accepting the Latin-only FRIZQT font as a Chinese fallback.
pub(crate) fn validate_ui_font(bytes: &[u8]) -> Result<(), String> {
    if bytes.is_empty() || bytes.len() > 32 * 1024 * 1024 {
        return Err("Browser UI font is empty or exceeds the 32 MiB limit".into());
    }
    let font = fontdue::Font::from_bytes(bytes, fontdue::FontSettings::default())
        .map_err(|error| format!("Invalid browser UI font: {error}"))?;
    if "艾泽拉斯幸存者法术天赋装备等级地图经验金币开始设置"
        .chars()
        .any(|ch| font.lookup_glyph_index(ch) == 0)
    {
        return Err("Browser UI font does not contain the required Chinese glyphs".into());
    }
    Ok(())
}

/// Called by the bootstrap only if the asset index contains no package CJK
/// font. This separate OFL font is not embedded in the WASM or written to MPQ.
#[wasm_bindgen]
pub fn install_ui_font(bytes: Vec<u8>) -> Result<(), JsValue> {
    validate_ui_font(&bytes).map_err(|error| JsValue::from_str(&error))?;
    UI_FONT
        .set(bytes)
        .map_err(|_| JsValue::from_str("The browser UI font is already installed"))
}

pub(crate) fn notify(stage: &str, detail: &str) {
    if let Some(window) = web_sys::window() {
        if let Ok(callback) =
            js_sys::Reflect::get(&window, &JsValue::from_str("__myth_survivors_boot"))
        {
            if let Some(function) = callback.dyn_ref::<js_sys::Function>() {
                let _ = function.call2(
                    &JsValue::NULL,
                    &JsValue::from_str(stage),
                    &JsValue::from_str(detail),
                );
            }
        }
    }
}

/// The page holds its exclusive profile Web Lock for the running session.
#[wasm_bindgen]
pub fn start_web(data_url: String) -> Result<(), JsValue> {
    std::panic::set_hook(Box::new(|info| {
        console_error_panic_hook::hook(info);
        notify("error", &info.to_string());
    }));
    let _ = console_log::init_with_level(log::Level::Warn);
    crate::profile::authorize_browser_session();
    notify("loading", "");
    crate::app::run_browser(&data_url).map_err(|error| JsValue::from_str(&error.to_string()))
}

// These entry points instantiate in isolated Workers. They never start winit,
// touch the profile, or create another gameplay simulation.
#[wasm_bindgen]
pub fn audio_worker_init(config_json: String) -> Result<(), JsValue> {
    myth_audio::web_worker::audio_worker_init(config_json)
}
#[wasm_bindgen]
pub fn audio_worker_command(command_json: String) -> Result<(), JsValue> {
    myth_audio::web_worker::audio_worker_command(command_json)
}
#[wasm_bindgen]
pub fn audio_worker_pcm(id: u32, pcm: Vec<f32>, sample_rate: u32) -> Result<(), JsValue> {
    myth_audio::web_worker::audio_worker_pcm(id, pcm, sample_rate)
}
#[wasm_bindgen]
pub fn audio_worker_pcm_begin(id: u32, frames: u32, sample_rate: u32) -> Result<(), JsValue> {
    myth_audio::web_worker::audio_worker_pcm_begin(id, frames, sample_rate)
}
#[wasm_bindgen]
pub fn audio_worker_pcm_append(id: u32, pcm: Vec<f32>) -> Result<(), JsValue> {
    myth_audio::web_worker::audio_worker_pcm_append(id, pcm)
}
#[wasm_bindgen]
pub fn audio_worker_pcm_end(id: u32) -> Result<(), JsValue> {
    myth_audio::web_worker::audio_worker_pcm_end(id)
}
#[wasm_bindgen]
pub fn audio_worker_render(frames: u32) -> Result<Vec<f32>, JsValue> {
    myth_audio::web_worker::audio_worker_render(frames)
}
#[wasm_bindgen]
pub fn audio_worker_status() -> String {
    myth_audio::web_worker::audio_worker_status()
}
#[wasm_bindgen]
pub fn audio_decode(bytes: Vec<u8>) -> Result<Vec<f32>, JsValue> {
    myth_audio::web_worker::audio_decode(bytes)
}
#[wasm_bindgen]
pub fn audio_decode_sample_rate() -> u32 {
    myth_audio::web_worker::audio_decode_sample_rate()
}
