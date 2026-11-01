//! Polymorph hit/death hooks. Ordinary casting is in the shared behavior executor.
use super::*;
impl Simulation {
    pub(in crate::simulation) fn try_polymorph(&mut self, target: EntityId) {
        let i = SkillId::Polymorph.index();
        if self.skill_levels[i] == 0
            || self.cooldowns[i] > 0.0
            || self
                .enemies
                .iter()
                .filter(|e| e.polymorph_until > self.ticks)
                .count()
                >= 3
        {
            return;
        }
        let Some(enemy) = self.enemies.iter().find(|e| {
            e.id == target
                && e.hp > 0.0
                && !e.boss
                && e.archetype_id != 9600
                && !self.is_guardian(e.id)
                && e.polymorph_until <= self.ticks
        }) else {
            return;
        };
        let position = enemy.position;
        let skill = self.skill(SkillId::Polymorph);
        if self.rng.f32() >= skill.proc_chance {
            return;
        }
        self.cooldowns[i] = skill.cooldown;
        self.cooldown_written(SkillId::Polymorph);
        if let Some(e) = self.enemies.iter_mut().find(|e| e.id == target) {
            e.polymorph_until = self.ticks + 600;
            e.casting_until = None;
        }
        self.events.push(Event::Cast {
            skill: SkillId::Polymorph,
            origin: self.position,
            target: position,
            radius: skill.radius,
            duration: 10.0,
        });
        self.events.push(Event::SpellApplied {
            skill: SkillId::Polymorph,
            target,
            position,
        });
    }
    pub(in crate::simulation) fn pop_polymorph(&mut self, position: Vec2, max_hp: f32) {
        let skill = self.skill(SkillId::Polymorph);
        let damage = (max_hp * 0.15).min(skill.damage);
        // Clear every affected sheep first. The original has a recursive proc guard;
        // a pop may hurt another sheep but cannot start an unbounded chain.
        let mut targets = vec![];
        for e in &mut self.enemies {
            if e.position.distance(position) <= skill.radius + e.radius {
                e.polymorph_until = 0;
                targets.push(e.id);
            }
        }
        self.events.push(Event::SpellBurst {
            skill: SkillId::ArcaneExplosion,
            position,
            radius: skill.radius,
        });
        for &target in &targets {
            self.polymorph_explosion_hit(target, damage);
        }
        // VA14596465d..145964911: match Effect13 by spell key, multiply the
        // uncritical explosion damage, then hit surviving original targets in
        // the same call. Both passes roll critical independently per target.
        let echo = self
            .equipment
            .spell_bonuses(SkillId::Polymorph)
            .repeat_explosion_fraction;
        if echo > 0.0
            && targets
                .iter()
                .any(|id| self.enemies.iter().any(|e| e.id == *id))
        {
            self.events.push(Event::SpellBurst {
                skill: SkillId::ArcaneExplosion,
                position,
                radius: skill.radius,
            });
            for target in targets {
                self.polymorph_explosion_hit(target, damage * echo);
            }
        }
    }
}

#[cfg(test)]
#[path = "mage_tests.rs"]
mod tests;
