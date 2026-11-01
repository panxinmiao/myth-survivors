//! Actual Game casts and occupied aura slots into Menilla's source SpellKit router.
use super::*;
use menilla_world::sound::spell::{AuraSound, Output, SpellKitSound};

impl WowAudio {
    pub(super) fn reset_spell_sounds(&mut self) {
        self.spell_audio.clear();
        self.aura_audio.clear();
        self.casting_sounds.clear();
    }
    pub(super) fn route_spell_sounds(&mut self, events: impl IntoIterator<Item = SpellKitSound>) {
        let mut router = std::mem::take(&mut self.spell_audio);
        if let Err(error) = router.route(events, self) {
            self.failures
                .insert("source_spell_sounds".into(), error.to_string());
        }
        self.spell_audio = router;
    }
    pub(super) fn spell_on(
        &mut self,
        entity: u64,
        spell_id: u32,
        kit: Option<u32>,
        position: [f32; 3],
    ) {
        if let Some(kit_sound) = kit {
            self.route_spell_sounds([SpellKitSound::Play {
                entity,
                spell_id,
                kit_sound,
                position: Some(position),
            }]);
        }
    }
    pub(super) fn spell_at(&mut self, kit: Option<u32>, position: [f32; 3]) {
        if let Some(kit_sound) = kit {
            self.route_spell_sounds([SpellKitSound::PlayAt {
                pos: position,
                kit_sound,
            }]);
        }
    }
    pub(super) fn stop_spell_hold(&mut self, entity: u64, spell_id: Option<u32>) {
        self.route_spell_sounds([SpellKitSound::StopHold { entity, spell_id }]);
    }
    pub(super) fn sync_spell_facts(
        &mut self,
        snapshot: &Snapshot,
        ended: bool,
        space: &dyn SoundSpace,
    ) {
        self.spell_audio.begin_frame();
        let stopped: Vec<_> = self
            .casting_sounds
            .iter()
            .filter(|(owner, spell)| ended || !cast_active(snapshot, **owner, **spell))
            .map(|(&owner, &spell)| (owner, spell))
            .collect();
        for (owner, spell) in stopped {
            self.stop_spell_hold(owner, Some(spell));
            self.casting_sounds.remove(&owner);
        }
        // Source kit channels follow only when looping && source.is_some(). One-shots
        // retain their launch point and continue after aura/caster teardown.
        let gone: Vec<_> = self
            .channels
            .iter()
            .filter_map(|channel| {
                let owner = channel.source?;
                (owner != HERO_OWNER
                    && owner != AMBIENCE_OWNER
                    && owner != crate::presentation::wow_actor_pose::TALENT_PET_OWNER
                    && !snapshot.enemies.iter().any(|e| e.id == owner)
                    && !snapshot.summons.iter().any(|s| s.id == owner))
                .then_some(owner)
            })
            .collect();
        for owner in gone {
            self.engine.stop_owner(owner);
            self.spell_audio.despawn(owner);
        }
        for channel in &self.channels {
            if channel.tracked {
                if let Some(owner) = channel.source.filter(|&o| o != AMBIENCE_OWNER) {
                    if let Some(position) =
                        space.unit_origin((owner != HERO_OWNER).then_some(owner))
                    {
                        self.engine.set_position(channel.voice, position);
                    }
                }
            }
        }
    }
    pub(super) fn sync_aura_sound_facts(
        &mut self,
        snapshot: &Snapshot,
        ended: bool,
        space: &dyn SoundSpace,
    ) {
        let facts = crate::presentation::wow_auras::occupied(snapshot)
            .filter(|_| !ended && !snapshot.waiting_for_movement)
            .filter_map(|fact| {
                Some(AuraSound {
                    entity: fact.owner.unwrap_or(HERO_OWNER),
                    spell_id: fact.spell_id,
                    kit_sound: self.spell(fact.spell_id).state?,
                    position: space.unit_origin(fact.owner),
                })
            })
            .collect::<Vec<_>>();
        let events = self.aura_audio.sync(facts);
        self.route_spell_sounds(events);
    }
}
impl Output for WowAudio {
    fn kit_looping(&self, kit: u32) -> bool {
        self.kits
            .get(kit)
            .is_some_and(|k| k.flags & sound_kit_flags::LOOPING != 0)
    }
    fn play(&mut self, kit: u32, position: Option<[f32; 3]>, source: Option<u64>) -> Result<bool> {
        // Preserve source Ok(false) gates versus a missing/decode/open error: only
        // Ok attempts may replace the unit's held-loop identity.
        self.try_play_kit_scaled(
            kit,
            position,
            Bus::Sfx,
            source,
            false,
            VoiceLane::Default,
            1.,
        )
        .map(|voice| voice.is_some())
    }
    fn stop_source_kit(&mut self, source: u64, kit: u32) {
        let engine = &mut self.engine;
        self.channels.retain(|channel| {
            if channel.source == Some(source) && channel.kit == kit {
                engine.stop_voice(channel.voice);
                false
            } else {
                true
            }
        });
    }
}
