//! Cast target policies: source ordering is explicit and independent of execution.
use super::behavior::CastContract;
use super::*;
impl Simulation {
    pub(super) fn cast_targets(
        &mut self,
        id: SkillId,
        s: &SkillSnapshot,
        behavior: SpellBehavior,
        contract: CastContract,
    ) -> Vec<(EntityId, Vec2)> {
        match contract {
            CastContract::Volley => self.volley_targets(id, s),
            CastContract::InsertionArea => self
                .enemies
                .iter()
                .filter(|e| {
                    if behavior == SpellBehavior::Cone {
                        let delta = e.position - self.position;
                        let distance = delta.length();
                        let (sin, cos) = self.locomotion.facing.sin_cos();
                        distance > 0.0001
                            && distance <= s.range
                            && (delta.x * (-sin) + delta.z * (-cos)) / distance > 0.5
                    } else {
                        e.position.distance(self.position) <= s.radius + e.radius
                    }
                })
                .map(|e| (e.id, e.position))
                .collect(),
            CastContract::ContactSequence => {
                let area = behavior == SpellBehavior::SelfArea;
                self.contact_targets(
                    id,
                    if area { s.radius } else { s.range },
                    area,
                    s.target_count,
                )
                .into_iter()
                .map(|id| {
                    let point = self.enemies.iter().find(|e| e.id == id).unwrap().position;
                    (id, point)
                })
                .collect()
            }
            _ => {
                let area = matches!(
                    behavior,
                    SpellBehavior::SelfArea | SpellBehavior::GroundArea | SpellBehavior::Totem
                );
                let range = if behavior == SpellBehavior::Totem {
                    25.
                } else if area && s.range <= 0. {
                    s.radius
                } else {
                    s.range
                };
                if behavior == SpellBehavior::TargetDot {
                    self.class_dot_targets(id, range, s.target_count)
                } else {
                    self.class_targets(
                        self.position,
                        range,
                        if area || behavior == SpellBehavior::Cone {
                            0
                        } else {
                            s.target_count.max(1)
                        },
                    )
                }
            }
        }
    }

    fn volley_targets(&mut self, id: SkillId, s: &SkillSnapshot) -> Vec<(EntityId, Vec2)> {
        let mut candidates: Vec<_> = self
            .enemies
            .iter()
            .filter_map(|e| {
                let distance = e.position.distance(self.position);
                let guardian = self.guardian_status(e.id);
                if e.hp <= 0. || distance > s.range || guardian == Some(GuardianStatus::Dormant) {
                    return None;
                }
                let priority = e.boss
                    || guardian == Some(GuardianStatus::Awake)
                    || (id == SkillId::ArcaneMissiles && e.elite);
                Some((e.id, e.position, distance, priority))
            })
            .collect();
        candidates.sort_by(|a, b| b.3.cmp(&a.3).then(a.2.total_cmp(&b.2)).then(a.0.cmp(&b.0)));
        let repeated = matches!(id, SkillId::FireBlast | SkillId::ArcaneMissiles);
        if repeated && candidates.iter().any(|c| c.3) {
            candidates.retain(|c| c.3);
        }
        let mut targets: Vec<_> = candidates
            .into_iter()
            .map(|(id, point, _, _)| (id, point))
            .collect();
        if repeated && !targets.is_empty() {
            for i in (1..targets.len()).rev() {
                let pick = (self.rng.next() % (i as u64 + 1)) as usize;
                targets.swap(i, pick);
            }
            targets = targets
                .iter()
                .cycle()
                .take(s.target_count as usize)
                .copied()
                .collect();
        } else {
            targets.truncate(s.target_count as usize);
        }
        targets
    }

    pub(super) fn cast_ground_target(
        &mut self,
        id: SkillId,
        s: &SkillSnapshot,
        contract: CastContract,
    ) -> Option<Vec2> {
        if contract == CastContract::DenseGround {
            let mut best: Option<(usize, EntityId, Vec2)> = None;
            for candidate in &self.enemies {
                if candidate.position.distance(self.position) > s.range {
                    continue;
                }
                let count = self
                    .enemies
                    .iter()
                    .filter(|e| e.position.distance(candidate.position) <= s.radius + e.radius)
                    .count();
                if best.as_ref().is_none_or(|&(n, entity, _)| {
                    count > n || (count == n && candidate.id < entity)
                }) {
                    best = Some((count, candidate.id, candidate.position));
                }
            }
            return best.map(|(_, _, target)| target);
        }
        let targets = self.cast_targets(id, s, SpellBehavior::GroundArea, contract);
        if targets.is_empty() {
            return None;
        }
        self.amulet_first_hit(id, targets[0].0);
        Some(if s.range <= 0. {
            self.position
        } else {
            targets
                .iter()
                .max_by_key(|(_, p)| {
                    self.enemies
                        .iter()
                        .filter(|e| e.position.distance(*p) <= s.radius + e.radius)
                        .count()
                })
                .unwrap()
                .1
        })
    }

    pub(super) fn contact_targets(
        &self,
        id: SkillId,
        range: f32,
        area: bool,
        count: u32,
    ) -> Vec<EntityId> {
        let mut candidates: Vec<_> = self
            .enemies
            .iter()
            .filter(|e| {
                e.hp > 0.
                    && self.guardian_status(e.id) != Some(GuardianStatus::Dormant)
                    && e.position.distance(self.position)
                        <= range + if area { e.radius } else { 0. }
                    && (id != SkillId::Rend
                        || self.warrior_rend_layers(e.id) < self.dot_stack_limit() as usize)
            })
            .collect();
        candidates.sort_by(|a, b| {
            let p = |e: &Enemy| {
                e.boss || self.guardian_status(e.id) == Some(GuardianStatus::Awake) || e.elite
            };
            p(b).cmp(&p(a))
                .then_with(|| {
                    if id == SkillId::Execute {
                        let below_a = a.hp < a.max_hp * 0.3;
                        let below_b = b.hp < b.max_hp * 0.3;
                        below_b.cmp(&below_a).then_with(|| {
                            if below_a && below_b {
                                (a.hp / a.max_hp).total_cmp(&(b.hp / b.max_hp))
                            } else {
                                a.position
                                    .distance(self.position)
                                    .total_cmp(&b.position.distance(self.position))
                            }
                        })
                    } else if id == SkillId::Rend {
                        let layers = |target| self.warrior_rend_layers(target);
                        layers(a.id).cmp(&layers(b.id)).then_with(|| {
                            a.position
                                .distance(self.position)
                                .total_cmp(&b.position.distance(self.position))
                        })
                    } else {
                        a.position
                            .distance(self.position)
                            .total_cmp(&b.position.distance(self.position))
                    }
                })
                .then(a.id.cmp(&b.id))
        });
        if !area {
            candidates.truncate(count as usize);
        }
        candidates.into_iter().map(|e| e.id).collect()
    }
}
