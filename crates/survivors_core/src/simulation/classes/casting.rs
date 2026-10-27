//! Simulation casting rules. The parent owns all mutable state.
use super::*;

impl Simulation {
    pub(super) fn class_targets(
        &self,
        origin: Vec2,
        range: f32,
        count: u32,
    ) -> Vec<(EntityId, Vec2)> {
        let mut targets: Vec<_> = self
            .enemies
            .iter()
            .filter(|e| {
                e.hp > 0.
                    && self.guardian_status(e.id) != Some(GuardianStatus::Dormant)
                    && e.position.distance(origin) <= range + e.radius
            })
            .map(|e| {
                (
                    e.id,
                    e.position,
                    e.boss || self.guardian_status(e.id) == Some(GuardianStatus::Awake),
                    e.elite,
                    e.position.distance(origin),
                )
            })
            .collect();
        targets.sort_by(|a, b| {
            b.2.cmp(&a.2)
                .then(b.3.cmp(&a.3))
                .then(a.4.total_cmp(&b.4))
                .then(a.0.cmp(&b.0))
        });
        if count > 0 {
            targets.truncate(count as usize)
        }
        targets.into_iter().map(|(id, p, ..)| (id, p)).collect()
    }

    pub(super) fn class_cast_visual(&mut self, id: SkillId, target: Vec2, s: &SkillSnapshot) {
        self.events.push(Event::Cast {
            skill: id,
            origin: self.position,
            target,
            radius: s.radius,
            duration: if s.duration > 0. { s.duration } else { 0.5 },
        });
    }

    pub(super) fn class_hit(
        &mut self,
        id: SkillId,
        target: EntityId,
        damage: f32,
        attack: Option<u64>,
        hits: &mut Vec<Hit>,
    ) {
        let (damage, critical) = self.roll_damage(damage);
        hits.push(Hit {
            attack_id: attack,
            target,
            skill: id,
            damage,
            critical,
        });
    }

    pub(super) fn class_melee_start(&mut self, id: SkillId) -> Option<u64> {
        if !matches!(
            id.definition().behavior,
            SpellBehavior::Melee | SpellBehavior::Execute
        ) && !matches!(
            id,
            SkillId::BladeFlurry | SkillId::Swipe | SkillId::Whirlwind
        ) {
            return None;
        }
        self.melee.next_attack += 1;
        let attack = self.melee.next_attack;
        self.melee.attack_outcomes.insert(attack, (id, Vec::new()));
        self.events.push(Event::MeleeAttackStarted {
            attack_id: attack,
            skill: id,
        });
        Some(attack)
    }
}
