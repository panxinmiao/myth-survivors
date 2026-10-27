//! Original-client pickup economy, with Myth collision-safe placement.
use super::*;
use std::collections::VecDeque;

impl RegionId {
    /// Source base drops, before the selected adventure difficulty multiplier.
    /// Final-boss weapons are separate rolls; foreign-region bosses have no row.
    pub fn gear_drops_for_boss(self, class: ClassId, boss: BossId) -> Vec<(GearId, f32)> {
        if boss.index() / 5 != usize::from(self.raw()) {
            return Vec::new();
        }
        let slot = self.gear_drop_slots()[boss.stage()];
        let slots = if boss.stage() == 4 {
            8..class.gear_slot_count()
        } else {
            slot..slot + 1
        };
        slots
            .map(|slot| {
                (
                    GearId::from_parts_for_class(class, slot, self.gear_quality())
                        .expect("source class and region gear"),
                    self.gear_drop_chance(),
                )
            })
            .collect()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LootKind {
    Gold,
    Cache,
    Guardian,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LootPickupSnapshot {
    pub id: EntityId,
    pub position: Vec2,
    pub kind: LootKind,
    pub value: u32,
}
#[derive(Clone, Debug, PartialEq)]
pub struct LootSnapshot {
    pub gold: u32,
    pub cache_cost: u32,
    pub gold_earned: u32,
    pub caches_opened: u32,
    pub pickups: Vec<LootPickupSnapshot>,
    pub pending_rewards: usize,
    /// Every equipment drop this run, including already-owned duplicates.
    pub gear_drops: Vec<GearId>,
    pub new_gear_drops: Vec<GearId>,
}
#[derive(Clone, Debug, PartialEq)]
pub(super) struct LootState {
    pub(super) gold: u32,
    pub(super) cache_cost: u32,
    pub(super) gold_earned: u32,
    pub(super) caches_opened: u32,
    pub(super) run_gear_drops: Vec<GearId>,
    pub(super) new_gear_drops: Vec<GearId>,
    pickups: Vec<LootPickupSnapshot>,
    next_cache_tick: u64,
    paid_rerolls: u32,
    pending: VecDeque<EquipmentSource>,
    gear_drops: Vec<GearId>,
}
impl Default for LootState {
    fn default() -> Self {
        Self {
            gold: 0,
            cache_cost: 20,
            gold_earned: 0,
            caches_opened: 0,
            run_gear_drops: Vec::new(),
            new_gear_drops: Vec::new(),
            pickups: Vec::new(),
            next_cache_tick: 3600,
            paid_rerolls: 0,
            pending: VecDeque::new(),
            gear_drops: Vec::new(),
        }
    }
}
impl LootState {
    pub(super) fn snapshot(&self) -> LootSnapshot {
        LootSnapshot {
            gold: self.gold,
            cache_cost: self.cache_cost,
            gold_earned: self.gold_earned,
            caches_opened: self.caches_opened,
            pickups: self.pickups.clone(),
            pending_rewards: self.pending.len(),
            gear_drops: self.run_gear_drops.clone(),
            new_gear_drops: self.new_gear_drops.clone(),
        }
    }
    pub(super) fn fingerprint(&self) -> u64 {
        let mut h = 0xcbf29ce484222325_u64;
        let mut add = |v: u64| {
            h ^= v;
            h = h.wrapping_mul(0x100000001b3);
        };
        add(self.gold as u64);
        add(self.cache_cost as u64);
        add(self.gold_earned as u64);
        add(self.caches_opened as u64);
        for list in [&self.run_gear_drops, &self.new_gear_drops] {
            add(list.len() as u64);
            for id in list {
                add(id.raw() as u64);
            }
        }
        add(self.next_cache_tick);
        add(self.paid_rerolls as u64);
        add(self.pending.len() as u64);
        for source in &self.pending {
            add(*source as u64);
        }
        add(self.gear_drops.len() as u64);
        for id in &self.gear_drops {
            add(id.raw() as u64);
        }
        add(self.pickups.len() as u64);
        for p in &self.pickups {
            add(p.id);
            add(p.kind as u64);
            add(p.value as u64);
            add(p.position.x.to_bits() as u64);
            add(p.position.z.to_bits() as u64);
        }
        h
    }
}

impl Simulation {
    pub(super) fn guardian_equipment_reward(&mut self, position: Vec2, kills: u32) {
        self.add_loot(LootKind::Gold, position, 25 + 5 * kills);
        self.loot.pending.push_back(EquipmentSource::Guardian);
    }
    fn add_loot(&mut self, kind: LootKind, position: Vec2, value: u32) {
        let id = self.serial();
        self.loot.pickups.push(LootPickupSnapshot {
            id,
            kind,
            position,
            value,
        });
    }
    /// Called exactly once after the dead boss's progress is marked defeated.
    pub(super) fn equipment_enemy_died(
        &mut self,
        position: Vec2,
        elite: bool,
        boss_id: Option<BossId>,
    ) {
        if let Some(boss_id) = boss_id {
            let killed = self.bosses.iter().filter(|b| b.defeated).count() as u32;
            self.add_loot(LootKind::Gold, position, 40 + 20 * killed);
            // Each source zone selects its tier and four fixed armor slots;
            // the final boss rolls each class weapon independently (including
            // Rogue/Shaman's second weapon). Slot/quality are not random.
            let difficulty = (1.0 + 2.0 * (self.config.enemy_density - 100.0) / 100.0).min(2.0);
            for (id, chance) in self
                .config
                .region_id
                .gear_drops_for_boss(self.config.class_id, boss_id)
            {
                if self.rng.f32() < chance * difficulty {
                    self.loot.gear_drops.push(id);
                }
            }
            // AppUpdate drains the original game's drop queue and grants it to
            // the permanent profile in this same frame, regardless of outcome.
            self.settle_gear_drops();
        } else if elite {
            self.add_loot(LootKind::Gold, position, 15);
            // Original elites drop an ordinary purchased cache, not a free card.
            self.add_loot(LootKind::Cache, position, 0);
        } else if self.rng.f32() < 0.165 / (self.config.enemy_density / 100.0).max(0.01) {
            let value = 2 + (self.rng.f32() * 3.0) as u32;
            self.add_loot(LootKind::Gold, position, value);
        }
    }
    /// Source AppUpdate immediately drains the game's boss-reward queue into
    /// the profile. Repeated settlement is harmless; a drop never auto-equips.
    pub(super) fn settle_gear_drops(&mut self) {
        for id in std::mem::take(&mut self.loot.gear_drops) {
            self.loot.run_gear_drops.push(id);
            let is_new = self.gear.grant(id);
            self.events.push(Event::GearLooted { id, is_new });
            if is_new {
                self.loot.new_gear_drops.push(id);
                self.events.push(Event::GearGranted { id });
            }
        }
    }

    fn random_cache_position(&mut self) -> Option<Vec2> {
        for _ in 0..12 {
            let a = self.rng.f32() * std::f32::consts::TAU;
            let distance = self.rng.range(18.0, 50.0);
            let mut p = self.position + Vec2::new(a.cos(), a.sin()) * distance;
            if let Some(radius) = self.config.battlefield_radius {
                let delta = p - self.config.start_position;
                if delta.length() > radius {
                    p = self.config.start_position + delta.normalized() * radius;
                }
            }
            // Source checks its navigation mask + terrain. Myth uses the imported
            // collision/ground authority and doesn't place a cache inside a tree.
            if self.blocked(p, HERO_RADIUS) || self.floor(p).is_none() {
                continue;
            }
            return Some(p);
        }
        None
    }

    /// Run only during Playing; no clock, pickups, or purchase evolves in menus.
    pub(super) fn step_equipment_pickups(&mut self) {
        if self.phase != Phase::Playing {
            return;
        }
        if self.ticks >= self.loot.next_cache_tick {
            self.loot.next_cache_tick = self.ticks + 4200;
            if self
                .loot
                .pickups
                .iter()
                .filter(|p| p.kind == LootKind::Cache)
                .count()
                < 3
            {
                if let Some(position) = self.random_cache_position() {
                    self.add_loot(LootKind::Cache, position, 0);
                }
            }
        }
        let mut remove = Vec::new();
        let magnet = self.magnet();
        // Reverse collection order matches the original collected-index vector.
        for i in (0..self.loot.pickups.len()).rev() {
            let p = self.loot.pickups[i];
            let radius = if p.kind == LootKind::Gold {
                magnet
            } else {
                3.0
            };
            if self.position.distance(p.position) > radius {
                continue;
            }
            match p.kind {
                LootKind::Gold => {
                    // Racial, run jewelry and permanent equipment share one bonus sum.
                    let amount = (p.value as f32 * (1.0 + self.bonuses().gold)).round() as u32;
                    self.loot.gold = self.loot.gold.saturating_add(amount);
                    self.loot.gold_earned = self.loot.gold_earned.saturating_add(amount);
                    self.events.push(Event::GoldCollected {
                        amount,
                        total: self.loot.gold,
                    });
                }
                LootKind::Cache => {
                    if self.loot.gold < self.loot.cache_cost {
                        continue;
                    }
                    let cost = self.loot.cache_cost;
                    self.loot.gold -= cost;
                    self.loot.caches_opened = self.loot.caches_opened.saturating_add(1);
                    self.loot.cache_cost = next_cache_cost(cost);
                    self.loot.pending.push_back(EquipmentSource::Cache);
                    self.events.push(Event::CacheOpened { cost });
                }
                LootKind::Guardian => {
                    self.loot.pending.push_back(EquipmentSource::Guardian);
                }
            }
            remove.push(i);
        }
        for i in remove {
            self.loot.pickups.remove(i);
        }
        self.maybe_open_equipment_offer();
    }

    pub(super) fn equipment_context(&self) -> EquipmentContext {
        // Original pool filter VA14597c580 is based on source spell behavior,
        // not a whitelist of the first two migrated classes. Ground AoE does
        // not satisfy the kind-6 target-DoT gate.
        EquipmentContext {
            has_periodic_damage: self.skill_order.iter().any(|skill| {
                self.skill_levels[skill.index()] > 0
                    && skill.definition().behavior == SpellBehavior::TargetDot
            }),
            has_buffs: self.skill_order.iter().any(|skill| {
                self.skill_levels[skill.index()] > 0
                    && matches!(
                        skill.definition().behavior,
                        SpellBehavior::Buff | SpellBehavior::Barrier
                    )
            }),
        }
    }

    pub(super) fn maybe_open_equipment_offer(&mut self) {
        if self.phase != Phase::Playing
            || self.pending_levels > 0
            || self.equipment.offer().is_some()
        {
            return;
        }
        let Some(source) = self.loot.pending.pop_front() else {
            return;
        };
        let context = self.equipment_context();
        // Source first draws three distinct reward categories, then materializes
        // their cards. There is ONE weight-2.5 new-amulet entry, not sixteen.
        let mut pool: Vec<_> = self
            .equipment
            .candidates(context)
            .into_iter()
            .map(|c| (Some(c.id), c.weight))
            .collect();
        pool.push((None, 2.5));
        if let Some(amulet) = self.equipment.amulet() {
            pool.push((Some(amulet.id), 1.0));
        }
        let mut picks = Vec::new();
        let bonus = if source == EquipmentSource::Guardian {
            0.25
        } else {
            0.0
        };
        let weights = quality_weights(self.level, self.bonuses().luck, bonus);
        let mut categories = Vec::new();
        for _ in 0..3 {
            if pool.is_empty() {
                break;
            }
            let mut roll = self.rng.f32() * pool.iter().map(|c| c.1).sum::<f32>();
            let mut index = pool.len() - 1;
            for (i, candidate) in pool.iter().enumerate() {
                if roll < candidate.1 {
                    index = i;
                    break;
                }
                roll -= candidate.1;
            }
            categories.push(pool.remove(index).0);
        }
        for category in categories {
            if let Some(id) = category {
                let quality = if let Some(amulet) = id.amulet() {
                    amulet.quality
                } else {
                    quality_from_roll(weights, self.rng.f32())
                };
                picks.push((id, quality));
            } else {
                let quality = quality_from_roll(
                    quality_weights(self.level, self.bonuses().luck, bonus + 0.5),
                    self.rng.f32(),
                );
                let choices = self.new_amulet_candidates(quality);
                let id = if choices.is_empty() {
                    JewelryId::from_index(23).expect("source fallback Mark of Fordring")
                } else {
                    choices[(self.rng.f32() * choices.len() as f32) as usize]
                };
                picks.push((id, id.amulet().expect("amulet category").quality));
            }
        }
        if let Ok(offer) = self.equipment.open_offer(source, &picks) {
            let revision = offer.revision;
            self.phase = Phase::EquipmentChoice;
            self.clear_held_movement();
            self.jump_pending = false;
            self.events
                .push(Event::EquipmentOffered { source, revision });
        }
    }

    /// VA14597d0e8..1ba appends one legendary definition per learned spell,
    /// only to quality4. The currently worn neck is removed from the new pool.
    fn new_amulet_candidates(&self, quality: u8) -> Vec<JewelryId> {
        let previous = self.equipment.amulet().map(|i| i.id);
        JewelryId::ALL
            .into_iter()
            .filter(|id| {
                id.amulet().is_some_and(|a| a.quality == quality)
                    && Some(*id) != previous
                    && id.spell_amulet().is_none_or(|a| {
                        a.skill.class_id() == self.config.class_id
                            && self.skill_levels[a.skill.index()] > 0
                    })
            })
            .collect()
    }

    pub(super) fn reroll_cost(&self) -> u32 {
        if self.rerolls_remaining > 0 {
            0
        } else {
            paid_reroll_cost(self.loot.paid_rerolls)
        }
    }
    pub(super) fn pay_reroll(&mut self) -> Result<(), CommandError> {
        if self.rerolls_remaining > 0 {
            self.rerolls_remaining -= 1;
            return Ok(());
        }
        let cost = self.reroll_cost();
        if self.loot.gold < cost {
            return Err(CommandError::NoRerolls);
        }
        self.loot.gold -= cost;
        self.loot.paid_rerolls = self.loot.paid_rerolls.saturating_add(1);
        Ok(())
    }
    fn validate_equipment_revision(&self, revision: u64) -> Result<(), CommandError> {
        if self.phase != Phase::EquipmentChoice {
            return Err(CommandError::WrongPhase);
        }
        if self
            .equipment
            .offer()
            .is_none_or(|o| o.revision != revision)
        {
            return Err(CommandError::StaleOffer);
        }
        Ok(())
    }
    pub(super) fn reroll_equipment(&mut self, revision: u64) -> Result<(), CommandError> {
        self.validate_equipment_revision(revision)?;
        self.pay_reroll()?;
        let source = self
            .equipment
            .dismiss_offer(revision)
            .map_err(|_| CommandError::StaleOffer)?;
        self.loot.pending.push_front(source);
        self.phase = Phase::Playing;
        self.maybe_open_equipment_offer();
        Ok(())
    }
    fn award_skip_gold(&mut self) -> Result<(), CommandError> {
        if !self.config.skip_unlocked {
            return Err(CommandError::SkipLocked);
        }
        // Source grant145920470 applies the normal gold multiplier and rounding.
        let amount = (skip_base_gold(self.loot.cache_cost) as f32 * (1.0 + self.bonuses().gold))
            .round() as u32;
        self.loot.gold = self.loot.gold.saturating_add(amount);
        self.loot.gold_earned = self.loot.gold_earned.saturating_add(amount);
        self.events.push(Event::GoldCollected {
            amount,
            total: self.loot.gold,
        });
        Ok(())
    }
    pub(super) fn skip_equipment(&mut self, revision: u64) -> Result<(), CommandError> {
        self.validate_equipment_revision(revision)?;
        self.award_skip_gold()?;
        self.equipment
            .dismiss_offer(revision)
            .map_err(|_| CommandError::StaleOffer)?;
        self.phase = Phase::Playing;
        self.maybe_open_equipment_offer();
        Ok(())
    }
    pub(super) fn skip_upgrade(&mut self, revision: u64) -> Result<(), CommandError> {
        if revision != self.offer_revision {
            return Err(CommandError::StaleOffer);
        }
        if self.phase != Phase::LevelUp {
            return Err(CommandError::WrongPhase);
        }
        self.award_skip_gold()?;
        self.offer = None;
        self.offer_revision = self.offer_revision.wrapping_add(1);
        self.pending_levels = self.pending_levels.saturating_sub(1);
        self.accumulator = 0.0;
        if self.pending_levels > 0 {
            self.roll_offer();
        } else {
            self.phase = Phase::Playing;
            self.maybe_open_equipment_offer();
        }
        Ok(())
    }

    pub(super) fn choose_equipment(
        &mut self,
        index: usize,
        revision: u64,
    ) -> Result<(), CommandError> {
        if self.phase != Phase::EquipmentChoice {
            return Err(CommandError::WrongPhase);
        }
        let old_max = self.max_hp();
        let choice = self
            .equipment
            .choose(index, revision)
            .map_err(|error| match error {
                EquipmentError::StaleRevision => CommandError::StaleOffer,
                EquipmentError::NoOffer | EquipmentError::PendingOffer => CommandError::WrongPhase,
                _ => CommandError::InvalidChoice,
            })?;
        // Source re-derivation grants the positive delta of max HP immediately.
        self.hp = (self.hp + (self.max_hp() - old_max).max(0.0)).min(self.max_hp());
        self.events.push(Event::EquipmentEquipped {
            id: choice.id,
            quality: choice.result.quality,
            rank: choice.result.rank,
        });
        self.phase = Phase::Playing;
        if self.pending_levels > 0 {
            self.phase = Phase::LevelUp;
            self.roll_offer();
        } else {
            self.maybe_open_equipment_offer();
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn isolated() -> Simulation {
        let mut s = Simulation::with_config(
            42,
            Config {
                enemy_types: vec![],
                bosses: vec![],
                max_enemies: 0,
                ..Config::default()
            },
        );
        s.phase = Phase::Playing;
        s.waiting_for_movement = false;
        s
    }
    #[test]
    fn free_and_paid_rerolls_share_price_across_spell_and_jewelry_and_stale_inputs_are_atomic() {
        let mut s = isolated();
        s.rerolls_remaining = 1;
        s.loot.gold = 1000;
        s.loot.pending.push_back(EquipmentSource::Cache);
        s.maybe_open_equipment_offer();
        let old = s.equipment.offer().unwrap().revision;
        s.command(Command::RerollEquipment { revision: old })
            .unwrap();
        assert_eq!(s.rerolls_remaining, 0);
        assert_eq!(s.loot.gold, 1000);
        assert_eq!(s.reroll_cost(), 100);
        let hash = s.state_hash();
        assert_eq!(
            s.command(Command::RerollEquipment { revision: old }),
            Err(CommandError::StaleOffer)
        );
        assert_eq!(s.state_hash(), hash);
        let r = s.equipment.offer().unwrap().revision;
        s.command(Command::RerollEquipment { revision: r }).unwrap();
        assert_eq!(s.loot.gold, 900);
        assert_eq!(s.reroll_cost(), 300);
        s.equipment
            .dismiss_offer(s.equipment.offer().unwrap().revision)
            .unwrap();
        s.pending_levels = 1;
        s.phase = Phase::LevelUp;
        s.roll_offer();
        s.command(Command::RerollUpgrade {
            offer_revision: s.offer_revision,
        })
        .unwrap();
        assert_eq!(s.loot.gold, 600);
        assert_eq!(s.reroll_cost(), 900);
        let hash = s.state_hash();
        assert_eq!(
            s.command(Command::RerollUpgrade {
                offer_revision: s.offer_revision
            }),
            Err(CommandError::NoRerolls)
        );
        assert_eq!(s.state_hash(), hash);
    }
    #[test]
    fn legendary_offer_appends_only_learned_spells_and_removes_equipped_neck() {
        let mut s = isolated();
        s.skill_levels.fill(0);
        for quality in 0..=4 {
            assert!(s
                .new_amulet_candidates(quality)
                .iter()
                .all(|id| id.spell_amulet().is_none()));
        }
        s.skill_levels[SkillId::Fireball.index()] = 1;
        let fireball = JewelryId::from_key("legendary:fireball").unwrap();
        let only = s
            .new_amulet_candidates(4)
            .into_iter()
            .filter(|id| id.spell_amulet().is_some())
            .collect::<Vec<_>>();
        assert_eq!(only, vec![fireball]);
        assert!(!s.new_amulet_candidates(3).contains(&fireball));
        let revision = s
            .equipment
            .open_offer(EquipmentSource::Guardian, &[(fireball, 4)])
            .unwrap()
            .revision;
        s.equipment.choose(0, revision).unwrap();
        assert!(!s.new_amulet_candidates(4).contains(&fireball));
        s.skill_levels.fill(1);
        assert_eq!(
            s.new_amulet_candidates(4)
                .into_iter()
                .filter(|id| id.spell_amulet().is_some())
                .count(),
            12
        );
        // Worn necklace still has its separate rank-up category.
        let revision = s
            .equipment
            .open_offer(EquipmentSource::Cache, &[(fireball, 4)])
            .unwrap()
            .revision;
        s.equipment.choose(0, revision).unwrap();
        assert_eq!(s.equipment.amulet().unwrap().rank, 2);
    }
    #[test]
    fn skip_is_locked_by_default_and_quotes_cache_based_base_but_grants_modified_gold() {
        let mut s = isolated();
        s.pending_levels = 1;
        s.phase = Phase::LevelUp;
        s.roll_offer();
        s.loot.cache_cost = 206;
        let revision = s.offer_revision;
        let hash = s.state_hash();
        assert_eq!(
            s.command(Command::SkipUpgrade {
                offer_revision: revision
            }),
            Err(CommandError::SkipLocked)
        );
        assert_eq!(s.state_hash(), hash);
        s.config.skip_unlocked = true;
        assert_eq!(s.snapshot().skip_gold, Some(51));
        s.command(Command::SkipUpgrade {
            offer_revision: revision,
        })
        .unwrap();
        assert_eq!(s.loot.gold, 61);
        assert_eq!(s.phase, Phase::Playing);
        let hash = s.state_hash();
        assert_eq!(
            s.command(Command::SkipUpgrade {
                offer_revision: revision
            }),
            Err(CommandError::StaleOffer)
        );
        assert_eq!(s.state_hash(), hash);
        assert_eq!(paid_reroll_cost(100), u32::MAX);
        assert_eq!(skip_base_gold(20), 10);
    }
    #[test]
    fn settlement_keeps_actual_income_and_opened_caches_separate_from_spending_and_guardians() {
        let mut s = isolated();
        s.add_loot(LootKind::Gold, s.position, 100);
        s.step_equipment_pickups();
        assert_eq!(s.loot.gold_earned, 120);
        s.add_loot(LootKind::Cache, s.position, 0);
        s.step_equipment_pickups();
        assert_eq!(s.loot.gold, 100);
        assert_eq!(s.loot.caches_opened, 1);
        s.rerolls_remaining = 0;
        s.pay_reroll().unwrap();
        assert_eq!(s.loot.gold, 0);
        assert_eq!(s.loot.gold_earned, 120);
        s.equipment
            .dismiss_offer(s.equipment.offer().unwrap().revision)
            .unwrap();
        s.phase = Phase::Playing;
        s.guardian_equipment_reward(s.position, 1);
        s.step_equipment_pickups();
        assert_eq!(s.loot.gold_earned, 156);
        assert_eq!(s.loot.caches_opened, 1);
        s.finish(false);
        let r = s.result.as_ref().unwrap();
        assert_eq!(r.gold_earned, 156);
        assert_eq!(r.caches_opened, 1);
        s.begin();
        assert_eq!(s.loot.gold_earned, 0);
        assert_eq!(s.loot.caches_opened, 0);
    }
    #[test]
    fn immediate_grant_drains_work_queue_but_keeps_all_drop_history_and_new_collection_count() {
        let mut s = isolated();
        let id = GearId::from_parts(0, 0).unwrap();
        s.loot.gear_drops.extend([id, id]);
        s.settle_gear_drops();
        assert!(s.loot.gear_drops.is_empty());
        assert_eq!(s.loot.run_gear_drops, vec![id, id]);
        assert_eq!(s.loot.new_gear_drops, vec![id]);
        s.settle_gear_drops();
        assert_eq!(s.loot.snapshot().gear_drops, vec![id, id]);
        let receipts: Vec<_> = s
            .events
            .iter()
            .filter_map(|event| match event {
                Event::GearLooted { id, is_new } => Some((*id, *is_new)),
                _ => None,
            })
            .collect();
        assert_eq!(receipts, vec![(id, true), (id, false)]);
        s.finish(true);
        let r = s.result.as_ref().unwrap();
        assert_eq!(r.gear_drops, vec![id, id]);
        assert_eq!(r.new_gear_drops, vec![id]);
        s.begin();
        assert!(s.loot.run_gear_drops.is_empty());
        assert_eq!(s.gear.snapshot().owned, vec![id]);
    }
    #[test]
    fn original_cache_requires_gold_and_escalates_price_only_on_purchase() {
        let mut s = isolated();
        s.add_loot(LootKind::Cache, s.position, 0);
        s.step_equipment_pickups();
        assert_eq!(s.loot.cache_cost, 20);
        assert!(s.equipment.offer().is_none());
        s.add_loot(LootKind::Gold, s.position, 20);
        s.step_equipment_pickups();
        assert_eq!(s.loot.gold, 4);
        assert_eq!(s.loot.cache_cost, 31);
        assert!(s.equipment.offer().is_some());
        assert_eq!(s.phase, Phase::EquipmentChoice);
        let ticks = s.ticks;
        let hash = s.state_hash();
        s.step(1.0);
        assert_eq!(s.ticks, ticks);
        assert_eq!(s.state_hash(), hash);
    }
    #[test]
    fn elite_is_paid_cache_and_restart_clears_entire_run_economy() {
        let mut s = isolated();
        s.equipment_enemy_died(s.position, true, None);
        s.step_equipment_pickups();
        assert_eq!(s.loot.gold, 18);
        assert!(s.equipment.offer().is_none());
        assert_eq!(s.loot.pickups.len(), 1);
        s.begin();
        assert_eq!(s.loot, LootState::default());
        assert!(s.equipment.items().is_empty());
    }
    #[test]
    fn permanent_loadout_rederives_real_hp_magnet_and_gold_and_survives_restart() {
        let mut s = isolated();
        s.phase = Phase::Menu;
        let head = GearId::from_parts(0, 0).unwrap();
        let waist = GearId::from_parts(3, 4).unwrap();
        let mut profile = GearProfile::default();
        profile.grant(head);
        profile.grant(waist);
        s.restore_gear(profile.snapshot()).unwrap();
        assert_eq!(s.max_hp(), 215.0);
        s.command(Command::EquipGear { id: head }).unwrap();
        s.command(Command::EquipGear { id: waist }).unwrap();
        assert_eq!(s.max_hp(), 223.0);
        assert!((s.magnet() - 9.0 * (1.0 + 0.12 * 4.6 * 0.7)).abs() < 1e-5);
        s.begin();
        s.waiting_for_movement = false;
        assert_eq!(s.gear.snapshot().equipped[0], Some(head));
        s.add_loot(LootKind::Gold, s.position, 100);
        s.step_equipment_pickups();
        assert_eq!(s.loot.gold, 139);
        assert_eq!(
            s.command(Command::UnequipGear { slot: 0 }),
            Err(CommandError::WrongPhase)
        );
        assert_eq!(s.gear.snapshot().equipped[0], Some(head));
    }
    #[test]
    fn boss_gear_is_fixed_source_slot_and_settlement_is_idempotent() {
        let mut s = isolated();
        s.config.enemy_density = 150.0; // source difficulty multiplier 2 => guaranteed .6*2 roll.
        for boss in BossId::ALL {
            s.equipment_enemy_died(s.position, false, Some(boss));
        }
        assert_eq!(
            s.gear
                .snapshot()
                .owned
                .iter()
                .map(|id| id.raw())
                .collect::<Vec<_>>(),
            vec![108000, 108100, 108200, 108300, 108800]
        );
        assert!(s.loot.gear_drops.is_empty());
        assert_eq!(s.gear.snapshot().owned.len(), 5);
        assert!(s.gear.snapshot().equipped.iter().all(Option::is_none));
        s.settle_gear_drops();
        assert_eq!(
            s.events
                .iter()
                .filter(|e| matches!(e, Event::GearGranted { .. }))
                .count(),
            5
        );
        s.begin();
        assert_eq!(s.gear.snapshot().owned.len(), 5);
    }
}
