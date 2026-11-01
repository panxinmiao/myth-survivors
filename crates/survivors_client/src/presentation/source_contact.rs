//! Only the game's real result/identity facts; Menilla owns marker association.
use menilla_world::sound::{
    combat::CombatAnimationEvent,
    contact::{AttackOwner, ContactReceipt, ContactResult, Contacts},
};
use survivors_core::{EnemyAttackKind, Event, Phase, Snapshot};
#[derive(Default)]
pub(crate) struct ContactHost {
    run: Option<u64>,
    contacts: Contacts,
    active: bool,
}
impl ContactHost {
    pub(crate) fn sync(&mut self, snapshot: &Snapshot, events: &[Event]) {
        if self.run != Some(snapshot.run_id) {
            self.contacts.clear();
            self.run = Some(snapshot.run_id);
        }
        self.active = snapshot.phase == Phase::Playing && !snapshot.waiting_for_movement;
        if snapshot.phase == Phase::Menu {
            self.contacts.clear();
            return;
        }
        for event in events {
            match event {
                Event::MeleeAttackResolved {
                    attack_id, hits, ..
                } => self.contacts.accept(
                    AttackOwner::Player(*attack_id),
                    0,
                    hits.iter()
                        .map(|hit| ContactResult {
                            victim: hit.target,
                            damage: hit.damage,
                            absorbed: 0.,
                            immune: false,
                            melee: true,
                            critical: Some(hit.critical),
                            crushing: false,
                        })
                        .collect(),
                ),
                Event::EnemyAttackResolved {
                    id, kind, outcome, ..
                } => self.contacts.accept(
                    AttackOwner::Creature(*id),
                    *id,
                    vec![ContactResult {
                        victim: 0,
                        damage: outcome.damage,
                        absorbed: outcome.absorbed,
                        immune: outcome.immune,
                        melee: *kind == EnemyAttackKind::Melee,
                        critical: Some(false),
                        crushing: false,
                    }],
                ),
                _ => {}
            }
        }
        self.contacts
            .retain_creatures(|id| snapshot.enemies.iter().any(|e| e.id == id));
    }
    pub(crate) fn hero_marker(
        &mut self,
        attack: u64,
        instance: u64,
        ident: [u8; 4],
        position: [f32; 3],
    ) -> Vec<ContactReceipt> {
        if !self.active {
            return Vec::new();
        }
        self.contacts
            .marker(AttackOwner::Player(attack), instance, ident, position)
    }
    pub(crate) fn npc_marker(&mut self, event: CombatAnimationEvent) -> Vec<ContactReceipt> {
        if !self.active {
            return Vec::new();
        }
        self.contacts.marker(
            AttackOwner::Creature(event.attacker),
            event.instance,
            event.ident,
            event.position,
        )
    }
}

/// The Core receipt remains exact after multiple fixed-step batches concatenate.
pub(crate) fn direct_melee_hurts(events: &[Event]) -> std::collections::BTreeSet<usize> {
    events
        .iter()
        .enumerate()
        .filter_map(|(index, event)| {
            let Event::EnemyAttackResolved {
                kind: EnemyAttackKind::Melee,
                hurt_event_back: Some(back),
                ..
            } = event
            else {
                return None;
            };
            let hurt = index.checked_sub(*back as usize)?;
            matches!(events.get(hurt), Some(Event::HeroHurt { .. })).then_some(hurt)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn explicit_core_hurt_receipt_survives_batch_prefix_and_preserves_other_damage() {
        let hurt = Event::HeroHurt {
            damage: 5.,
            hp: 95.,
        };
        let events = vec![
            hurt.clone(),
            hurt.clone(),
            Event::LevelUp { level: 2 },
            Event::EnemyAttackResolved {
                id: 7,
                position: survivors_core::Vec2::ZERO,
                kind: EnemyAttackKind::Melee,
                outcome: survivors_core::DamageTakenOutcome {
                    damage: 5.,
                    absorbed: 0.,
                    immune: false,
                },
                hurt_event_back: Some(2),
            },
        ];
        assert_eq!(
            direct_melee_hurts(&events),
            std::collections::BTreeSet::from([1])
        );
        let mut prefixed = vec![hurt];
        prefixed.extend(events);
        assert_eq!(
            direct_melee_hurts(&prefixed),
            std::collections::BTreeSet::from([2])
        );
    }
    #[test]
    fn actual_contact_receipt_needs_no_audio_device_or_audio_object() {
        let mut snapshot = survivors_core::Simulation::new(73).snapshot();
        snapshot.phase = Phase::Playing;
        snapshot.waiting_for_movement = false;
        let events = [Event::MeleeAttackResolved {
            attack_id: 8,
            skill: survivors_core::SkillId::Cleave,
            hits: vec![survivors_core::MeleeHitOutcome {
                target: 7,
                position: survivors_core::Vec2::ZERO,
                creature_source_id: 600,
                damage: 4.,
                critical: true,
            }],
        }];
        let mut host = ContactHost::default();
        host.sync(&snapshot, &events);
        assert!(host.hero_marker(8, 2, *b"$CSS", [0.; 3]).is_empty());
        let receipt = host.hero_marker(8, 2, *b"$CAH", [1., 2., 3.]);
        assert_eq!(receipt.len(), 1);
        assert!(receipt[0].result.damaging_melee());
        assert!(
            !receipt[0].result.crushing,
            "a critical is not a crushing blow"
        );
        assert!(host.hero_marker(8, 2, *b"$CAH", [1., 2., 3.]).is_empty());
    }
}
