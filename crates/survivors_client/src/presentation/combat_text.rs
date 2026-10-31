//! Game result binding for Menilla's source WORLDTEXTSTRING host.
//! Damage, ownership, spell identity and pause/run boundaries come from Core.
use benilla_ui::script::UiScript;
use menilla_assets::spell_visual::SourceSpellCatalog;
use menilla_world::presentation::combat_text::{self as source, DamageSource};
use myth::math::Vec3;
use serde_json::{Value, json};
use std::sync::Arc;
use survivors_core::{Event, Phase, Snapshot};

#[derive(Default)]
pub struct CombatText {
    run: Option<u64>,
    pub(crate) backend: source::CombatText,
    spells: Option<Arc<SourceSpellCatalog>>,
    missing_anchors: u64,
}
impl CombatText {
    pub fn set_spell_catalog(&mut self, spells: Arc<SourceSpellCatalog>) {
        self.spells = Some(spells);
    }
    pub fn set_source_ui(&mut self, script: &UiScript) {
        self.backend.set_source_ui(script);
    }
    pub fn clear_run(&mut self) {
        self.run = None;
        self.backend.clear();
        self.missing_anchors = 0;
    }
    /// One call per consumed Core event batch. Name points are supplied from the
    /// actual sampled model, including a dead actor retained by the world.
    pub fn sync(
        &mut self,
        snapshot: &Snapshot,
        events: &[Event],
        dt: f32,
        names: &dyn Fn(u64) -> Option<Vec3>,
    ) {
        if self.run != Some(snapshot.run_id) {
            self.clear_run();
            self.run = Some(snapshot.run_id);
        }
        self.backend.advance(if snapshot.phase == Phase::Playing {
            dt
        } else {
            0.
        });
        for event in events {
            let Some(hit) = resolved(event) else { continue };
            if !hit.damage.is_finite() || hit.damage <= 0. {
                continue;
            }
            let Some(overhead) = names(hit.target) else {
                self.missing_anchors += 1;
                continue;
            };
            let display = self
                .spells
                .as_ref()
                .and_then(|spells| spells.spells().get(hit.spell));
            self.backend.damage(
                hit.target,
                overhead,
                hit.source,
                source::melee_styled(display),
                hit.damage.round() as u32,
                hit.critical,
            );
        }
        self.backend.finish_batch();
    }
    pub fn stats(&self) -> Value {
        let mut stats = self.backend.stats();
        stats["missing_actor_namepoints"] = json!(self.missing_anchors);
        stats["game_binding"] = json!(
            "confirmed Core results; integer rounding for display only; no cast/intent/HP-diff numbers"
        );
        stats["source_ownership"] = json!(
            "Hit/Periodic/Racial/Amulet/Revival use hero contracts; SummonHit is player-created; enemy hazards suppressed"
        );
        stats
    }
}
struct Hit {
    target: u64,
    damage: f32,
    critical: bool,
    spell: u32,
    source: DamageSource,
}
fn resolved(event: &Event) -> Option<Hit> {
    let (target, damage, critical, spell, source) = match *event {
        Event::Hit {
            target,
            damage,
            critical,
            skill,
            ..
        }
        | Event::PeriodicHit {
            target,
            damage,
            critical,
            skill,
            ..
        } => (
            target,
            damage,
            critical,
            skill.definition().spell_id,
            DamageSource::Player,
        ),
        Event::RacialHit {
            target,
            damage,
            critical,
            spell_id,
            ..
        } => (target, damage, critical, spell_id, DamageSource::Player),
        Event::AmuletHit {
            target,
            damage,
            spell_id,
            ..
        } => (target, damage, false, spell_id, DamageSource::Player),
        Event::RevivalHit { target, damage, .. } =>
        // The existing game revival presentation is source Holy Nova 15237.
        {
            (target, damage, false, 15237, DamageSource::Player)
        }
        Event::SummonHit {
            target,
            damage,
            critical,
            spell_id,
            ..
        } => (target, damage, critical, spell_id, DamageSource::Pet),
        // EnemyHazardHit is explicitly another enemy's result. Source class K
        // suppresses it; warnings, melee intents and self injury are not numbers.
        _ => return None,
    };
    Some(Hit {
        target,
        damage,
        critical,
        spell,
        source,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use survivors_core::{Simulation, SkillId, Vec2};

    #[test]
    fn confirmed_results_keep_damage_and_source_ownership_without_intent_duplicates() {
        let simulation = Simulation::new(42);
        let hash = simulation.state_hash();
        let position = Vec2::new(2., -3.);
        let hero = Event::Hit {
            target: 9,
            position,
            damage: 53.25,
            critical: true,
            skill: SkillId::ArcaneMissiles,
        };
        let pet = Event::SummonHit {
            summon: 4,
            target: 9,
            position,
            damage: 11.,
            critical: false,
            spell_id: 3009,
        };
        let h = resolved(&hero).unwrap();
        assert_eq!(
            (h.target, h.damage, h.critical, h.source),
            (9, 53.25, true, DamageSource::Player)
        );
        assert_eq!(resolved(&pet).unwrap().source, DamageSource::Pet);
        for event in [
            Event::HeroHurt {
                damage: 5.,
                hp: 20.,
            },
            Event::RevivalPulse {
                position,
                radius: 8.,
                damage: 999.,
            },
            Event::EnemyHazardHit {
                owner: 8,
                target: 9,
                position,
                damage: 37.,
                spell_id: 20475,
            },
        ] {
            assert!(resolved(&event).is_none());
        }
        let mut text = CombatText::default();
        let mut snapshot = simulation.snapshot();
        snapshot.phase = Phase::Playing;
        text.sync(&snapshot, &[hero], 0., &|_| Some(Vec3::new(2., 4., -3.)));
        assert_eq!(text.stats()["admitted"], 1);
        text.sync(&snapshot, &[pet], 0., &|_| None);
        assert_eq!(text.stats()["missing_actor_namepoints"], 1);
        assert_eq!(simulation.state_hash(), hash);
        snapshot.run_id += 1;
        text.sync(&snapshot, &[], 0., &|_| None);
        assert_eq!(text.stats()["active"], 0);
    }
}
