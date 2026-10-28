//! Live Myth/winit application of client preferences, outside gameplay authority.
use crate::{
    presentation::camera::CameraInput,
    settings::{AudioSettings, CameraSettings, VideoSettings},
};
use myth::prelude::*;

/// An explicit launch argument overrides the saved language for this session.
/// Applying a settings draft later is a separate accepted user action.
pub(crate) fn resolve_locale(
    requested: Option<survivors_i18n::Locale>,
    saved: survivors_i18n::Locale,
) -> survivors_i18n::Locale {
    requested.unwrap_or(saved)
}

/// Apply directly to the live mixer. Existing static and streaming voices share
/// these buses; settings do not restart sounds or change gameplay state.
pub(crate) fn apply_audio(engine: &mut myth_audio::AudioEngine, settings: &AudioSettings) {
    use myth_audio::Bus;
    engine.set_master_volume(settings.master);
    for (bus, volume) in [
        (Bus::Music, settings.music),
        (Bus::Sfx, settings.sfx),
        (Bus::Ambience, settings.ambience),
        (Bus::Ui, settings.ui),
    ] {
        engine.set_bus_volume(bus, volume);
    }
}

pub(crate) fn apply_video(engine: &mut Engine, window: &dyn Window, settings: &VideoSettings) {
    let mut renderer = engine.renderer.settings().clone();
    renderer.vsync = settings.vsync;
    engine.renderer.update_settings(renderer);
    if let Some(scene) = engine.scene_manager.active_scene_mut() {
        scene.bloom.set_enabled(settings.bloom);
        if let Some(camera) = scene.active_camera.and_then(|id| scene.camera_mut(id)) {
            camera.aa_mode = if settings.fxaa {
                AntiAliasingMode::fxaa()
            } else {
                AntiAliasingMode::None
            };
        }
    }
    let native = crate::platform::native_window(window);
    if native.fullscreen().is_some() != settings.fullscreen {
        crate::platform::log_application_icon_readback(window, "before-fullscreen-change");
        native.set_fullscreen(
            settings
                .fullscreen
                .then(|| winit::window::Fullscreen::Borderless(native.current_monitor())),
        );
        crate::platform::log_application_icon_readback(window, "after-fullscreen-change");
    }
}

pub(crate) fn camera_input(mut input: CameraInput, settings: &CameraSettings) -> CameraInput {
    input.drag_pixels[0] *= settings.mouse_sensitivity;
    input.drag_pixels[1] *= settings.mouse_sensitivity * if settings.invert_y { -1. } else { 1. };
    input
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn launch_language_uses_saved_default_and_explicit_session_override() {
        use survivors_i18n::Locale::{EnUs, ZhCn};
        assert_eq!(resolve_locale(None, EnUs), EnUs);
        assert_eq!(resolve_locale(Some(ZhCn), EnUs), ZhCn);
        assert_eq!(resolve_locale(Some(EnUs), ZhCn), EnUs);
    }
    #[test]
    fn camera_preferences_scale_only_drag_and_invert_vertical_axis() {
        let input = CameraInput {
            drag_pixels: [10., -5.],
            zoom_steps: 2.,
            reset: true,
        };
        let configured = camera_input(
            input,
            &CameraSettings {
                mouse_sensitivity: 2.,
                invert_y: true,
                auto_follow: false,
            },
        );
        assert_eq!(configured.drag_pixels, [20., 10.]);
        assert_eq!(configured.zoom_steps, 2.);
        assert!(configured.reset);
    }

    #[test]
    fn audio_preferences_control_live_mixer_gain_mute_and_bus_isolation() {
        use myth_audio::{AudioConfig, AudioEngine, Bus, Playback};
        const BUSES: [Bus; 4] = [Bus::Music, Bus::Sfx, Bus::Ambience, Bus::Ui];
        fn volume(settings: &mut AudioSettings, bus: Bus, gain: f32) {
            match bus {
                Bus::Music => settings.music = gain,
                Bus::Sfx => settings.sfx = gain,
                Bus::Ambience => settings.ambience = gain,
                Bus::Ui => settings.ui = gain,
            }
        }
        fn energy(engine: &mut AudioEngine) -> f64 {
            // Render past the 15ms volume ramp. Measure a fixed integral number
            // of tone periods so oscillator phase cannot resemble gain changes.
            engine.render_offline_frames(4800).unwrap();
            engine
                .render_offline_frames(4800)
                .unwrap()
                .iter()
                .flatten()
                .map(|v| f64::from(*v).powi(2))
                .sum()
        }
        for bus in BUSES {
            let mut engine = AudioEngine::silent(AudioConfig {
                sample_rate: 48_000,
                master_volume: 1.,
                ..Default::default()
            });
            let tone: Vec<_> = (0..480)
                .map(|i| {
                    let sample = (i as f32 * std::f32::consts::TAU / 48.).sin() * 0.2;
                    [sample, sample]
                })
                .collect();
            let clip = engine.load_pcm(&tone, 48_000).unwrap();
            let voice = engine
                .play(
                    clip,
                    Playback {
                        bus,
                        looped: true,
                        ..Default::default()
                    },
                )
                .unwrap();
            let mut settings = AudioSettings {
                master: 1.,
                ..Default::default()
            };
            apply_audio(&mut engine, &settings);
            let baseline = energy(&mut engine);
            assert!(baseline > 10., "{bus:?} needs an audible reference");

            // Muting every other slider must leave this bus audible: catches
            // crossed bus assignments even if each individual mute looks right.
            for other in BUSES.into_iter().filter(|other| *other != bus) {
                volume(&mut settings, other, 0.);
            }
            apply_audio(&mut engine, &settings);
            assert!(
                (energy(&mut engine) / baseline - 1.).abs() < 0.002,
                "{bus:?} isolated"
            );

            volume(&mut settings, bus, 0.5);
            apply_audio(&mut engine, &settings);
            assert!(
                (energy(&mut engine) / baseline - 0.25).abs() < 0.002,
                "{bus:?} half amplitude"
            );
            settings.master = 0.5;
            apply_audio(&mut engine, &settings);
            assert!(
                (energy(&mut engine) / baseline - 0.0625).abs() < 0.002,
                "{bus:?} master and bus multiply"
            );
            settings.master = 0.;
            apply_audio(&mut engine, &settings);
            assert!(energy(&mut engine) < 0.00001, "{bus:?} master mute");
            settings.master = 1.;
            apply_audio(&mut engine, &settings);
            assert!(
                (energy(&mut engine) / baseline - 0.25).abs() < 0.002,
                "{bus:?} master unmute"
            );
            volume(&mut settings, bus, 0.);
            apply_audio(&mut engine, &settings);
            assert!(energy(&mut engine) < 0.00001, "{bus:?} bus mute");
            volume(&mut settings, bus, 1.);
            apply_audio(&mut engine, &settings);
            assert!(
                (energy(&mut engine) / baseline - 1.).abs() < 0.002,
                "{bus:?} bus unmute"
            );
            assert!(
                engine.is_playing(voice),
                "settings preserve the playing voice"
            );
            assert_eq!(engine.stats().played, 1, "settings never replay the sound");
        }
    }
}
