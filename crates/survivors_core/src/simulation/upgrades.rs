//! Simulation upgrades rules. The parent owns all mutable state.
use super::*;

impl Simulation {
    pub(super) fn roll_offer(&mut self) {
        // Original client text specifies three class spells: an unknown spell
        // consumes a slot; an owned spell gains a rank. Selection weights remain
        // explicit slice balance until the original executable is characterized.
        let mut pool: Vec<(SkillId, f32)> = self
            .config
            .class_id
            .skills()
            .iter()
            .filter(|id| self.skill_levels[id.index()] < MAX_SKILL_LEVEL)
            .filter(|id| {
                self.skill_levels[id.index()] > 0 || self.skill_order.len() < MAX_SPELL_SLOTS
            })
            .map(|&id| {
                (
                    id,
                    if self.skill_levels[id.index()] == 0 {
                        1.0
                    } else {
                        1.2
                    },
                )
            })
            .collect();
        let mut choices = Vec::new();
        while choices.len() < 3 && !pool.is_empty() {
            let total: f32 = pool.iter().map(|(_, weight)| weight).sum();
            let mut pick = self.rng.f32() * total;
            let mut index = pool.len() - 1;
            for (i, (_, weight)) in pool.iter().enumerate() {
                if pick < *weight {
                    index = i;
                    break;
                }
                pick -= weight;
            }
            let id = pool.swap_remove(index).0;
            let quality = quality_from_roll(
                quality_weights(self.level, self.bonuses().luck, 0.0),
                self.rng.f32(),
            );
            let rarity = [
                UpgradeRarity::Common,
                UpgradeRarity::Uncommon,
                UpgradeRarity::Rare,
                UpgradeRarity::Epic,
                UpgradeRarity::Legendary,
            ][quality as usize];
            let mut traits = self.available_traits(id);
            for i in (1..traits.len()).rev() {
                let pick = (self.rng.next() % (i as u64 + 1)) as usize;
                traits.swap(i, pick);
            }
            traits.truncate(if rarity == UpgradeRarity::Legendary {
                2
            } else {
                1
            });
            choices.push(self.describe_traits(UpgradeKind::Skill(id), rarity, &traits));
        }
        if choices.is_empty() {
            choices.push(self.describe_with_rarity(UpgradeKind::Heal, UpgradeRarity::Common));
        }
        self.offer_revision = self.offer_revision.wrapping_add(1);
        self.offer = Some(UpgradeOffer {
            revision: self.offer_revision,
            choices,
        });
        self.events.push(Event::OfferChanged {
            revision: self.offer_revision,
        });
    }

    pub(super) fn describe_with_rarity(
        &self,
        kind: UpgradeKind,
        rarity: UpgradeRarity,
    ) -> UpgradeChoice {
        self.describe_traits(kind, rarity, &[UpgradeTrait::Damage])
    }

    pub(super) fn available_traits(&self, id: SkillId) -> Vec<UpgradeTrait> {
        let i = id.index();
        id.definition()
            .upgrade_tags
            .iter()
            .filter_map(|tag| match tag {
                0 => Some(UpgradeTrait::Damage),
                1 if self.skill_cooldown_mult[i] > 0.20001 => Some(UpgradeTrait::Cooldown),
                2 if self.skill_target_count[i] < id.definition().targets.max(1) + 12 => {
                    Some(UpgradeTrait::Targets)
                }
                3 if self.skill_area_bonus[i] < 3.9999 => Some(UpgradeTrait::Area),
                4 if self.skill_duration_bonus[i] < 4.9999 => Some(UpgradeTrait::Duration),
                _ => None,
            })
            .collect()
    }

    pub(super) fn describe_traits(
        &self,
        kind: UpgradeKind,
        rarity: UpgradeRarity,
        traits: &[UpgradeTrait],
    ) -> UpgradeChoice {
        let mut choice = UpgradeChoice {
            kind,
            title: String::new(),
            description: String::new(),
            title_zh: String::new(),
            description_zh: String::new(),
            rarity,
            action: UpgradeAction::Recover,
            current_level: 0,
            next_level: 0,
            max_level: 0,
            damage_bonus: 0.0,
            preview: None,
            trait_effects: vec![],
        };
        if let UpgradeKind::Skill(id) = kind {
            let current = self.skill(id);
            let next_level = if current.level == 0 {
                1
            } else {
                current.level.saturating_add(traits.len() as u32)
            };
            let i = id.index();
            let q = rarity as usize;
            let mut damage_multiplier = if current.level == 0 {
                1.0 + rarity.learning_bonus()
            } else {
                1.0
            };
            if current.level > 0 {
                for (trait_index, &kind) in traits.iter().enumerate() {
                    let bonus = match kind {
                        UpgradeTrait::Damage => {
                            rarity.damage_bonus() / (1.0 + 0.5 * self.skill_damage_traits[i] as f32)
                        }
                        UpgradeTrait::Cooldown => {
                            ((self.skill_cooldown_mult[i] - 0.2) / 0.8).max(0.0)
                                * [0.07, 0.10, 0.13, 0.17, 0.23][q]
                        }
                        UpgradeTrait::Targets => [1.0_f32, 1.0, 1.0, 2.0, 2.0][q].min(
                            (id.definition().targets.max(1) + 12)
                                .saturating_sub(self.skill_target_count[i])
                                as f32,
                        ),
                        UpgradeTrait::Area => {
                            ((4.0 - self.skill_area_bonus[i]) * 0.25).max(0.0)
                                * [0.12, 0.18, 0.25, 0.35, 0.50][q]
                        }
                        UpgradeTrait::Duration => {
                            ((5.0 - self.skill_duration_bonus[i]) / 5.0).max(0.0)
                                * [0.15, 0.22, 0.30, 0.40, 0.60][q]
                        }
                    };
                    if kind == UpgradeTrait::Damage {
                        damage_multiplier *= 1.0 + bonus;
                    }
                    let rank = current.level.saturating_add(trait_index as u32 + 1);
                    damage_multiplier *= 1.0 + 0.04 / (1.0 + 0.125 * rank.saturating_sub(2) as f32);
                    choice
                        .trait_effects
                        .push(UpgradeTraitEffect { kind, bonus });
                }
            }
            let bonus = damage_multiplier - 1.0;
            let mut next = self.skill_at_bonus(
                id,
                next_level,
                (1.0 + current.damage_bonus) * damage_multiplier - 1.0,
            );
            for effect in &choice.trait_effects {
                match effect.kind {
                    UpgradeTrait::Damage => {}
                    UpgradeTrait::Cooldown => {
                        next.cooldown = current.cooldown / self.skill_cooldown_mult[i]
                            * (self.skill_cooldown_mult[i] - effect.bonus).max(0.2)
                    }
                    UpgradeTrait::Targets => next.target_count += effect.bonus as u32,
                    UpgradeTrait::Area => {
                        if id == SkillId::ConeOfCold {
                            next.range = current.range / (1.0 + self.skill_area_bonus[i])
                                * (1.0 + self.skill_area_bonus[i] + effect.bonus);
                        }
                        next.radius = current.radius / (1.0 + self.skill_area_bonus[i])
                            * (1.0 + self.skill_area_bonus[i] + effect.bonus)
                    }
                    UpgradeTrait::Duration => {
                        next.duration = current.duration / (1.0 + self.skill_duration_bonus[i])
                            * (1.0 + self.skill_duration_bonus[i] + effect.bonus)
                    }
                }
            }
            choice.title_zh = id.definition().name_zh.into();
            let learn = current.level == 0;
            choice.action = if learn {
                UpgradeAction::LearnSkill
            } else {
                UpgradeAction::EnhanceSkill
            };
            choice.current_level = current.level;
            choice.next_level = next.level;
            choice.max_level = MAX_SKILL_LEVEL;
            choice.damage_bonus = bonus;
            choice.preview = Some(next.clone());
            choice.title = format!("{} {} -> {}", id.name(), current.level, next.level);
            let mut lines = if learn {
                vec![
                    format!("伤害：{:.1}", next.damage),
                    format!("冷却：{:.2} 秒", next.cooldown),
                ]
            } else {
                vec![
                    format!("伤害：{:.1} → {:.1}", current.damage, next.damage),
                    format!("冷却：{:.2} → {:.2} 秒", current.cooldown, next.cooldown),
                ]
            };
            if matches!(
                id,
                SkillId::Fireball
                    | SkillId::Frostbolt
                    | SkillId::FireBlast
                    | SkillId::ArcaneMissiles
                    | SkillId::Pyroblast
            ) {
                if learn {
                    lines.push(format!("目标数量：{}", next.target_count));
                } else if current.target_count != next.target_count {
                    lines.push(format!(
                        "目标数量：{} → {}",
                        current.target_count, next.target_count
                    ));
                }
            }
            for (label, before, after, unit) in [
                ("半径", current.radius, next.radius, "码"),
                ("持续", current.duration, next.duration, "秒"),
            ] {
                if after > 0.0 {
                    lines.push(if learn {
                        format!("{label}：{after:.2} {unit}")
                    } else {
                        format!("{label}：{before:.2} → {after:.2} {unit}")
                    });
                }
            }
            if bonus > 0.0 {
                lines.push(format!("品质加成：+{:.0}% 伤害", bonus * 100.0));
            }
            for effect in &choice.trait_effects {
                if effect.kind != UpgradeTrait::Damage {
                    lines.push(format!("强化{}", effect.kind.label_zh()));
                }
            }
            if id == SkillId::IceBarrier {
                lines.retain(|line| !line.starts_with("伤害") && !line.starts_with("持续"));
                lines.insert(
                    0,
                    format!(
                        "吸收 {:.0} 伤害（生命上限 {:.0}%）\n护盾破碎后重新施放。",
                        next.absorb,
                        100.0 * next.absorb / self.max_hp()
                    ),
                );
            } else if id == SkillId::Polymorph {
                // Keep the exact mechanic and preview numbers without repeating
                // the same damage cap in both prose and the numeric row.
                if let Some(damage) = lines.first_mut() {
                    *damage = damage.replace("伤害：", "爆炸上限：");
                }
                lines.insert(
                    0,
                    "命中12%变羊：最多3只、10秒。\n再受击爆炸：敌人最大生命的15%。首领免疫。"
                        .into(),
                );
            } else if id == SkillId::ArcaneMissiles {
                lines.insert(0, "优先集中攻击首领/精英；目标不足可重复命中。".into());
            } else if id == SkillId::ConeOfCold {
                lines.insert(0, format!("前方120°、{:.1}码：伤害并减速。", next.range));
            }
            choice.description_zh = lines.join("\n");
            choice.description = format!(
                "Damage {:.1} -> {:.1}\nCooldown {:.2}s -> {:.2}s\nQuality bonus +{:.0}% damage",
                current.damage,
                next.damage,
                current.cooldown,
                next.cooldown,
                bonus * 100.0
            );
        } else {
            choice.title = "Second Wind".into();
            choice.description = "All spells are mastered; restore full health".into();
            choice.title_zh = "恢复生命".into();
            choice.description_zh = format!(
                "所有法术已满级\n生命：{:.0} → {:.0}",
                self.hp,
                self.max_hp()
            );
        }
        choice
    }
}
