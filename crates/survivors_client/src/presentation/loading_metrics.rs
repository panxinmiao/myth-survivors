//! Bounded browser timing samples for the cooperative publication budget.
//! These measure CPU work, not WebGPU completion time.
pub(crate) struct Stage {
    #[cfg(target_arch = "wasm32")]
    name: &'static str,
    #[cfg(target_arch = "wasm32")]
    key: String,
    #[cfg(target_arch = "wasm32")]
    started: web_time::Instant,
}
impl Stage {
    pub(crate) fn new(name: &'static str, key: &str) -> Self {
        #[cfg(not(target_arch = "wasm32"))]
        let _ = (name, key);
        Self {
            #[cfg(target_arch = "wasm32")]
            name,
            #[cfg(target_arch = "wasm32")]
            key: key.to_owned(),
            #[cfg(target_arch = "wasm32")]
            started: web_time::Instant::now(),
        }
    }
}
impl Drop for Stage {
    fn drop(&mut self) {
        #[cfg(target_arch = "wasm32")]
        {
            use wasm_bindgen::{JsCast, JsValue};
            let Some(window) = web_sys::window() else {
                return;
            };
            let ms = self.started.elapsed().as_secs_f64() * 1000.;
            let summary_name = JsValue::from_str("__myth_publication_summary");
            let summary = js_sys::Reflect::get(&window, &summary_name)
                .ok()
                .filter(|v| v.is_object())
                .unwrap_or_else(|| {
                    let value = js_sys::Object::new();
                    let _ = js_sys::Reflect::set(&window, &summary_name, &value);
                    value.into()
                });
            let stage = JsValue::from_str(self.name);
            let entry = js_sys::Reflect::get(&summary, &stage)
                .ok()
                .filter(|v| v.is_object())
                .unwrap_or_else(|| js_sys::Object::new().into());
            for (key, increment, maximum) in [
                ("count", 1., false),
                ("totalMs", ms, false),
                ("maxMs", ms, true),
            ] {
                let key = JsValue::from_str(key);
                let old = js_sys::Reflect::get(&entry, &key)
                    .ok()
                    .and_then(|v| v.as_f64())
                    .unwrap_or(0.);
                let value = if maximum {
                    old.max(ms)
                } else {
                    old + increment
                };
                let _ = js_sys::Reflect::set(&entry, &key, &JsValue::from_f64(value));
                if maximum && ms >= old {
                    let _ = js_sys::Reflect::set(
                        &entry,
                        &JsValue::from_str("maxKey"),
                        &JsValue::from_str(&self.key),
                    );
                }
            }
            let _ = js_sys::Reflect::set(&summary, &stage, &entry);
            if ms < 2. {
                return;
            }
            let name = JsValue::from_str("__myth_publication_metrics");
            let samples = js_sys::Reflect::get(&window, &name)
                .ok()
                .and_then(|v| v.dyn_into::<js_sys::Array>().ok())
                .unwrap_or_else(|| {
                    let samples = js_sys::Array::new();
                    let _ = js_sys::Reflect::set(&window, &name, &samples);
                    samples
                });
            let value = js_sys::Object::new();
            for (key, v) in [
                ("stage", JsValue::from_str(self.name)),
                ("key", JsValue::from_str(&self.key)),
                ("ms", JsValue::from_f64(ms)),
            ] {
                let _ = js_sys::Reflect::set(&value, &JsValue::from_str(key), &v);
            }
            samples.push(&value);
            if samples.length() > 512 {
                samples.shift();
            }
        }
    }
}
