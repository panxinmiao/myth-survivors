//! Autoplay unlocking belongs to the real WebAudio output, never to game state.
use crate::AudioError;
use std::sync::{
    atomic::{AtomicU64, Ordering},
    Arc,
};
use wasm_bindgen::{closure::Closure, JsCast};
use wasm_bindgen_futures::{spawn_local, JsFuture};
use web_sys::{AudioContext, AudioContextState, Event, EventTarget};

const GESTURES: [&str; 2] = ["pointerdown", "keydown"];

pub(super) struct Unlock {
    context: AudioContext,
    target: EventTarget,
    callback: Closure<dyn FnMut(Event)>,
    errors: Arc<AtomicU64>,
}

impl Unlock {
    pub(super) fn new(stream: &cpal::Stream, errors: Arc<AtomicU64>) -> Result<Self, AudioError> {
        let cpal::platform::StreamInner::WebAudio(stream) = stream.as_inner();
        let context = stream.audio_context().clone();
        let target: EventTarget = web_sys::window()
            .ok_or_else(|| AudioError::Device("WebAudio requires a browser window".into()))?
            .into();
        let callback_context = context.clone();
        let callback_errors = errors.clone();
        // Capture phase keeps the resume inside the trusted native DOM event,
        // even if the UI later consumes it or queues winit processing.
        let callback = Closure::new(move |_: Event| {
            if resume(&callback_context, callback_errors.clone()).is_err() {
                callback_errors.fetch_add(1, Ordering::Relaxed);
            }
        });
        let unlock = Self {
            context,
            target,
            callback,
            errors,
        };
        for gesture in GESTURES {
            unlock
                .target
                .add_event_listener_with_callback_and_bool(
                    gesture,
                    unlock.callback.as_ref().unchecked_ref(),
                    true,
                )
                .map_err(|error| {
                    AudioError::Device(format!("WebAudio gesture listener: {error:?}"))
                })?;
        }
        Ok(unlock)
    }

    pub(super) fn running(&self) -> bool {
        self.context.state() == AudioContextState::Running
    }

    pub(super) fn suspended(&self) -> bool {
        self.context.state() == AudioContextState::Suspended
    }

    pub(super) fn resume(&self) -> Result<(), AudioError> {
        resume(&self.context, self.errors.clone())
    }
}

fn resume(context: &AudioContext, errors: Arc<AtomicU64>) -> Result<(), AudioError> {
    if context.state() == AudioContextState::Running {
        return Ok(());
    }
    let promise = context
        .resume()
        .map_err(|error| AudioError::Device(format!("WebAudio resume: {error:?}")))?;
    // Do not call CPAL Stream::play again: it also schedules its output buffers
    // and would duplicate that scheduling on every keyboard or mouse event.
    spawn_local(async move {
        if JsFuture::from(promise).await.is_err() {
            errors.fetch_add(1, Ordering::Relaxed);
        }
    });
    Ok(())
}

impl Drop for Unlock {
    fn drop(&mut self) {
        for gesture in GESTURES {
            let _ = self.target.remove_event_listener_with_callback_and_bool(
                gesture,
                self.callback.as_ref().unchecked_ref(),
                true,
            );
        }
    }
}
