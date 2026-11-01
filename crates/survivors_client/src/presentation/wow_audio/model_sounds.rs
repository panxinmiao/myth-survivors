//! Device-only binding for Menilla's source model-marker and emitter lifecycle.
use super::*;
use menilla_world::sound::{Output, SourceSoundEvent};
use myth::prelude::Vec3;
use std::time::Duration;

struct Emitter {
    position: Vec3,
    voice: Option<(u32, VoiceId, f32)>,
}
#[derive(Default)]
pub(super) struct ModelEmitters {
    next: u64,
    emitters: HashMap<u64, Emitter>,
    starts: u64,
    one_shots: u64,
}
impl ModelEmitters {
    pub fn stats(&self) -> Value {
        json!({"live_emitters":self.emitters.len(),"loop_voices_started":self.starts,"one_shot_voices_started":self.one_shots})
    }
}
impl WowAudio {
    pub(crate) fn preload_model_sounds(&mut self, kits: impl IntoIterator<Item = u32>) {
        for kit in kits.into_iter().filter(|kit| *kit != 0) {
            self.preload_kit(kit);
        }
    }
    pub(crate) fn source_model_events(&mut self, events: Vec<SourceSoundEvent>, live: &[String]) {
        let dt = std::mem::take(&mut self.model_dt);
        let mut runtime = std::mem::take(&mut self.model_sounds);
        if let Err(error) = runtime.sync(events, live, dt, Vec3::from(self.listener), self) {
            self.failures
                .insert("source_model_events".into(), error.to_string());
        }
        self.model_sounds = runtime;
    }
}
impl Output for WowAudio {
    fn available(&self) -> bool {
        true
    }
    fn kit_looping(&self, kit: u32) -> bool {
        self.kits
            .get(kit)
            .is_some_and(|k| k.flags & sound_kit_flags::LOOPING != 0)
    }
    fn has_kit(&self, kit: u32) -> bool {
        self.kits.get(kit).is_some()
    }
    fn create(&mut self, position: Vec3) -> u64 {
        self.model_emitters.next += 1;
        let id = self.model_emitters.next;
        self.model_emitters.emitters.insert(
            id,
            Emitter {
                position,
                voice: None,
            },
        );
        id
    }
    fn reposition(&mut self, id: u64, position: Vec3) {
        if let Some(emitter) = self.model_emitters.emitters.get_mut(&id) {
            if emitter.position != position {
                emitter.position = position;
                if let Some((_, voice, _)) = emitter.voice {
                    self.engine.set_position(voice, position.to_array());
                }
            }
        }
    }
    fn playing(&self, id: u64, kit: u32) -> bool {
        self.model_emitters
            .emitters
            .get(&id)
            .and_then(|e| e.voice)
            .is_some_and(|(k, v, _)| k == kit && self.engine.is_playing(v))
    }
    fn gain(&mut self, id: u64, kit: u32, gain: f32) {
        if let Some((k, v, base)) = self.model_emitters.emitters.get(&id).and_then(|e| e.voice) {
            if k == kit {
                self.engine.set_voice_volume(v, base * gain, Duration::ZERO);
            }
        }
    }
    fn stop(&mut self, id: u64) {
        if let Some(emitter) = self.model_emitters.emitters.remove(&id) {
            if let Some((_, voice, _)) = emitter.voice {
                self.engine.stop_voice(voice);
            }
        }
    }
    fn start(&mut self, id: u64, kit: u32, position: Vec3) {
        if let Some(voice) = self.play_kit_in_lane(
            kit,
            Some(position.to_array()),
            Bus::Sfx,
            None,
            true,
            VoiceLane::ModelPool,
        ) {
            let base = self
                .channels
                .iter()
                .find(|c| c.voice == voice)
                .map_or(1., |c| c.base_volume);
            if let Some(emitter) = self.model_emitters.emitters.get_mut(&id) {
                emitter.voice = Some((kit, voice, base));
            }
            self.model_emitters.starts += 1;
        }
    }
    fn cull(&mut self, listener: Vec3) {
        for emitter in self.model_emitters.emitters.values_mut() {
            if let Some((kit, voice, _)) = emitter.voice {
                if self.kits.get(kit).is_some_and(|k| {
                    k.distance_cutoff > 0.
                        && emitter.position.distance_squared(listener) >= k.distance_cutoff.powi(2)
                }) {
                    self.engine.stop_voice(voice);
                    emitter.voice = None;
                }
            }
        }
    }
    fn one_shot(&mut self, kit: u32, position: Vec3) -> Result<()> {
        if self
            .play_kit(kit, Some(position.to_array()), Bus::Sfx, None, false)
            .is_some()
        {
            self.model_emitters.one_shots += 1;
        }
        Ok(())
    }
}
