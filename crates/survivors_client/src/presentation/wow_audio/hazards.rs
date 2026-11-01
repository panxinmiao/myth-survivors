//! Hazard-owned SpellVisual audio; damage pulses never re-arm a held voice.
use super::*;
use crate::presentation::benilla_effects::hazards::{holds_cast, live};
use survivors_core::HazardShape;

const CAST: u8 = 0;
const CHANNEL: u8 = 1;
const AREA: u8 = 2;

impl WowAudio {
    pub(super) fn sync_hazard_audio(
        &mut self,
        snapshot: &Snapshot,
        desired: &mut HashSet<LoopKey>,
        space: &dyn SoundSpace,
    ) {
        let point = |p: Vec2| space.ground_origin([p.x, p.z]);
        for hazard in snapshot.enemy_hazards.iter().filter(|h| live(snapshot, h)) {
            let sounds = self.spell(hazard.spell_id);
            let caster = snapshot
                .enemies
                .iter()
                .find(|e| e.id == hazard.owner)
                .map_or(hazard.position, |enemy| enemy.position);
            for (stage, kit, position) in [
                (
                    CAST,
                    holds_cast(hazard.shape).then_some(sounds.cast).flatten(),
                    hazard.position,
                ),
                (
                    CHANNEL,
                    sounds.channeled.then_some(sounds.channel).flatten(),
                    caster,
                ),
                (AREA, sounds.area, hazard.position),
            ] {
                if kit.is_none() {
                    continue;
                }
                let key = LoopKey::Hazard(hazard.id, stage);
                desired.insert(key);
                // start_loop respects SoundEntries::LOOPING. A one-shot source
                // still holds its receipt until the hazard ends; it is not replayed.
                let at = if stage == CHANNEL {
                    space.at(Some(hazard.owner), [position.x, position.z])
                } else {
                    point(position)
                };
                self.start_loop(key, kit, Some(at), f32::INFINITY, None);
                if let Some(voice) = self.loops.get(&key) {
                    self.engine.set_position(voice.voice, at);
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn hazard_trigger_audio(
        &mut self,
        snapshot: &Snapshot,
        id: u64,
        owner: u64,
        spell: u32,
        position: Vec2,
        shape: HazardShape,
        remaining: f32,
        space: &dyn SoundSpace,
    ) {
        let point = |p: Vec2| space.ground_origin([p.x, p.z]);
        if !self.hazard_lifecycle.claim(id, self.now, remaining) {
            return;
        }
        let release = self.hazard_lifecycle.release(owner, spell);
        if release {
            self.stop_spell_hold(owner, Some(spell));
            self.casting_sounds.remove(&owner);
        }
        let sounds = self.spell(spell);
        if release && !(remaining > 0. && holds_cast(shape)) {
            let caster = snapshot
                .enemies
                .iter()
                .find(|e| e.id == owner)
                .map_or(position, |enemy| enemy.position);
            self.spell_on(
                owner,
                spell,
                sounds.cast,
                space.at(Some(owner), [caster.x, caster.z]),
            );
        }
        // No owner cleanup may cut off the final hit when the caster dies in
        // this same drained batch. Held sources are cancelled by the snapshot.
        self.spell_at(sounds.impact, point(position));
        if remaining <= 0. {
            self.spell_at(sounds.area, point(position));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "reads original SpellVisual/SoundEntries and decodes actual MPQ boss audio"]
    fn installed_hazard_audio_keeps_one_source_voice_until_removed() {
        let manifest = json!({"models":{"mage":{
            "source_m2":"Character\\Human\\Female\\HumanFemale.m2",
            "validation":{"animations":[]}}},
            "region":{"loaded":false,"center_wow":[0.,0.,0.]}});
        let mut audio = WowAudio::new(
            Path::new(r"Data"),
            &manifest,
            false,
            None,
        )
        .unwrap();
        audio.music.set_automatic_enabled(&mut audio.engine, false);
        let mut s = survivors_core::Simulation::new(76).snapshot();
        s.phase = Phase::Playing;
        s.waiting_for_movement = false;
        s.enemies.push(survivors_core::EnemySnapshot {
            id: 81,
            level: 1,
            position: Vec2::ZERO,
            hp: 100.,
            max_hp: 100.,
            radius: 1.,
            boss: false,
            boss_id: None,
            archetype_id: 1010,
            elite: true,
            casting: None,
            attack_range: 2.,
            attack_cooldown_remaining: 0.,
            speed: 0.,
            root_remaining: 0.,
            slow_remaining: 0.,
            polymorph_remaining: 0.,
        });
        s.enemy_hazards.push(survivors_core::EnemyHazardSnapshot {
            id: 91,
            owner: 81,
            boss_id: None,
            spell_id: 16396,
            position: Vec2::ZERO,
            direction: Vec2::new(1., 0.),
            shape: HazardShape::Line {
                length: 26.,
                width: 5.,
            },
            remaining: 0.,
            active_remaining: 5.,
            cast_time: 1.8,
            active: true,
            damage: 10.,
            safe: false,
        });
        let event = Event::EnemyHazardTriggered {
            id: 91,
            owner: 81,
            spell_id: 16396,
            position: Vec2::ZERO,
            direction: Vec2::new(1., 0.),
            shape: HazardShape::Line {
                length: 26.,
                width: 5.,
            },
            active_remaining: 5.,
        };
        let sync = |audio: &mut WowAudio, s: &Snapshot, events: &[Event]| {
            audio.sync(
                s,
                events,
                0.02,
                [0.; 3],
                [0., 0., 0., 1.],
                &crate::presentation::wow_audio::ProbeSpace::default(),
                720,
            );
        };
        sync(&mut audio, &s, std::slice::from_ref(&event));
        let key = LoopKey::Hazard(91, CAST);
        assert!(
            audio.spell(16396).cast.is_some(),
            "actual breath cast kit is present"
        );
        let voice = audio
            .loops
            .get(&key)
            .unwrap_or_else(|| {
                panic!(
            "actual source breath audio missing: kit={:?}, files={:?}, failures={:?}, loops={:?}",
            audio.spell(16396).cast,
            audio.spell(16396).cast.and_then(|id|audio.kits.get(id)).map(|kit|&kit.files),
            audio.failures, audio.loops.keys().collect::<Vec<_>>()
        )
            })
            .voice;
        let plays = audio.plays.clone();
        let pcm = audio.engine.render_offline_frames(4800).unwrap();
        assert!(
            pcm.iter().flatten().any(|sample| sample.abs() > 1e-6),
            "source breath/impact PCM must be nonzero"
        );
        s.elapsed = 0.25;
        s.enemy_hazards[0].active_remaining = 4.75;
        s.enemy_hazards[0].direction = Vec2::new(0., 1.);
        sync(&mut audio, &s, &[event]);
        assert_eq!(audio.loops.get(&key).unwrap().voice, voice);
        assert_eq!(
            audio.plays, plays,
            "quarter-second damage tick must not replay cast or impact"
        );
        s.phase = Phase::Paused;
        sync(&mut audio, &s, &[]);
        assert_eq!(audio.loops.get(&key).unwrap().voice, voice);
        s.phase = Phase::Playing;
        s.enemy_hazards.clear();
        sync(&mut audio, &s, &[]);
        assert!(
            !audio.loops.contains_key(&key),
            "snapshot removal releases the held voice"
        );
        s.run_id += 1;
        s.phase = Phase::Menu;
        sync(&mut audio, &s, &[]);
        assert!(audio.loops.is_empty());
    }
}
