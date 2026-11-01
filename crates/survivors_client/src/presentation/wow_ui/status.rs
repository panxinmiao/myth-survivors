//! Snapshot-to-FrameXML feeds. Buff expiry and cast progress never advance here.
use super::*;
use benilla_ui::script::{AuraKey, AuraState, AuraTooltipView};

#[derive(Clone, Debug)]
struct PlayerAura {
    state: AuraState,
    description: String,
}

fn player_auras(s: &Snapshot, now: f64) -> Vec<PlayerAura> {
    if s.phase == Phase::Menu || s.hero.hp <= 0. {
        return Vec::new();
    }
    let level = s.hero.level.min(u8::MAX as u32) as u8;
    let mut auras = Vec::new();
    if s.hero.battle_shout_remaining > 0. {
        let def = SkillId::BattleShout.definition();
        let duration = s
            .skills
            .iter()
            .find(|v| v.id == SkillId::BattleShout)
            .map_or(def.duration, |v| v.duration);
        auras.push(PlayerAura {
            state: AuraState {
                spell_id: def.spell_id,
                name: Some(def.name_zh.into()),
                icon: Some(format!(r"Interface\Icons\{}", def.icon)),
                count: 1,
                level,
                helpful: true,
                duration: duration.into(),
                expiration_time: now + f64::from(s.hero.battle_shout_remaining),
                ..Default::default()
            },
            description: "战斗怒吼提高你造成的伤害。".into(),
        });
    }
    // The same occupied facts drive model auras. A shared shield total does
    // not identify a spell; timed class buffs retain their actual expiry.
    for fact in crate::presentation::wow_auras::occupied(s).filter(|fact| fact.owner.is_none()) {
        if auras
            .iter()
            .any(|aura| aura.state.spell_id == fact.spell_id)
        {
            continue;
        }
        let Some(skill) = SkillId::ALL
            .iter()
            .find(|skill| skill.definition().spell_id == fact.spell_id)
        else {
            continue;
        };
        let def = skill.definition();
        let buff = s
            .class_buffs
            .iter()
            .find(|buff| buff.remaining > 0. && buff.skill.definition().spell_id == fact.spell_id);
        let absorb = s.hero.absorb_aura_spell_id == Some(fact.spell_id);
        if buff.is_none() && !absorb {
            continue;
        }
        auras.push(PlayerAura {
            state: AuraState {
                spell_id: def.spell_id,
                name: Some(def.name_zh.into()),
                icon: Some(format!(r"Interface\Icons\{}", def.icon)),
                count: 1,
                level,
                helpful: true,
                duration: buff.map_or(0., |buff| f64::from(buff.total)),
                expiration_time: buff.map_or(0., |buff| now + f64::from(buff.remaining)),
                until_cancelled: buff.is_none(),
                ..Default::default()
            },
            description: if absorb && buff.is_none() {
                format!(
                    "吸收接下来的 {:.0} 点伤害。",
                    (s.hero.shield - s.racial.shield_remaining).max(0.)
                )
            } else {
                def.name_zh.into()
            },
        });
    }
    let racial = s.racial;
    if racial.active_remaining > 0. {
        auras.push(PlayerAura {
            state: AuraState {
                spell_id: racial.definition.spell_id,
                name: Some(racial.definition.name_zh.into()),
                icon: Some(format!(r"Interface\Icons\{}", racial.definition.icon)),
                count: 1,
                level,
                helpful: true,
                duration: racial.duration.into(),
                expiration_time: now + f64::from(racial.active_remaining),
                ..Default::default()
            },
            description: crate::ui::content_text::race_description(s.race_id),
        });
    }
    auras
}

fn rune_auras(s: &Snapshot, now: f64, spells: &benilla_formats::SpellCatalog) -> Vec<PlayerAura> {
    if s.phase == Phase::Menu || s.hero.hp <= 0. {
        return Vec::new();
    }
    s.runes
        .buffs
        .iter()
        .filter(|buff| buff.remaining > 0.)
        .map(|buff| {
            let def = buff.kind.definition();
            PlayerAura {
                state: AuraState {
                    spell_id: def.spell_id,
                    name: Some(def.name_zh.into()),
                    icon: spells
                        .get(def.spell_id)
                        .and_then(|spell| spell.icon.clone()),
                    count: 1,
                    level: s.hero.level.min(u8::MAX as u32) as u8,
                    helpful: true,
                    duration: buff.duration.into(),
                    expiration_time: now + f64::from(buff.remaining),
                    ..Default::default()
                },
                description: match buff.kind {
                    survivors_core::RuneKind::Speed => {
                        format!("移动速度提高 {:.0}%。", def.magnitude * 100.)
                    }
                    survivors_core::RuneKind::Berserking => {
                        format!("造成的伤害提高 {:.0}%。", def.magnitude * 100.)
                    }
                    survivors_core::RuneKind::Restoration => "恢复生命值。".into(),
                },
            }
        })
        .collect()
}

#[derive(Clone, Debug)]
struct CastDisplay {
    owner: u64,
    spell: u32,
    remaining: f32,
    total: f32,
    owner_name: String,
    priority: u8,
    distance: f32,
}

fn current_cast(s: &Snapshot, selected: Option<u64>) -> Option<CastDisplay> {
    if s.phase == Phase::Menu || s.hero.hp <= 0. {
        return None;
    }
    let mut casts = Vec::new();
    for enemy in s.enemies.iter().filter(|e| e.hp > 0.) {
        let guardian = s.guardians.lairs.iter().any(|lair| {
            lair.entity_id == Some(enemy.id) && lair.status == survivors_core::GuardianStatus::Awake
        });
        let priority = if enemy.boss {
            0
        } else if guardian {
            1
        } else if selected == Some(enemy.id) {
            2
        } else {
            3
        };
        let mut push = |spell, remaining: f32, total: f32| {
            if remaining > 0. && total > 0. && remaining.is_finite() && total.is_finite() {
                casts.push(CastDisplay {
                    owner: enemy.id,
                    spell,
                    remaining: remaining.min(total),
                    total,
                    owner_name: enemy_name(enemy, s.region_id),
                    priority,
                    distance: enemy.position.distance(s.hero.position),
                });
            }
        };
        // The core owns the actual cast window. Scheduled later waves and
        // grid cells remain warning hazards after the caster has finished.
        if let Some(cast) = enemy.casting {
            push(cast.spell_id, cast.remaining, cast.total);
        }
    }
    casts.sort_by(|a, b| {
        a.priority
            .cmp(&b.priority)
            .then(a.distance.total_cmp(&b.distance))
            .then(a.remaining.total_cmp(&b.remaining))
            .then(a.spell.cmp(&b.spell))
    });
    casts.into_iter().next()
}

pub(super) struct StatusFeed {
    spells: benilla_formats::SpellCatalog,
    names: HashMap<String, String>,
    aura_ids: Vec<u32>,
    auras: Vec<PlayerAura>,
    cast: Option<CastDisplay>,
}

impl StatusFeed {
    pub(super) fn new(data: &Path) -> UiResult<Self> {
        Ok(Self {
            spells: benilla_formats::load_spell_catalog(&mut Chain::open(data)?)?,
            names: serde_json::from_str(include_str!("cast-names-zh-CN.json"))?,
            aura_ids: Vec::new(),
            auras: Vec::new(),
            cast: None,
        })
    }

    pub(super) fn sync(
        &mut self,
        script: &mut UiScript,
        host: &mut OfflineHost,
        s: &Snapshot,
        selected: Option<u64>,
        errors: &mut Vec<String>,
    ) {
        // Feed after the one normal UiScript tick: expiry equals the current
        // snapshot remainder exactly, including pause, level-up and capture.
        self.auras = player_auras(s, script.now());
        self.auras.extend(rune_auras(s, script.now(), &self.spells));
        if let Some(spell) = s.hero.form_spell_id.and_then(|id| self.spells.get(id)) {
            self.auras.push(PlayerAura {
                state: AuraState {
                    spell_id: spell.id,
                    name: Some(spell.name.clone()),
                    icon: spell.icon.clone(),
                    count: 1,
                    helpful: true,
                    until_cancelled: true,
                    ..Default::default()
                },
                description: spell.name.clone(),
            });
        }
        let aura_ids: Vec<_> = self.auras.iter().map(|a| a.state.spell_id).collect();
        let changed = aura_ids != self.aura_ids;
        self.aura_ids = aura_ids;
        script.set_player_auras(self.auras.iter().map(|a| a.state.clone()).collect());
        script.set_unit_auras(
            1,
            Some(
                self.auras
                    .iter()
                    .map(|a| a.state.clone())
                    .collect::<Vec<_>>()
                    .into(),
            ),
        );
        for aura in &self.auras {
            script.set_aura_tooltip(
                AuraKey {
                    spell_id: aura.state.spell_id,
                    level: aura.state.level,
                    stack: 1,
                },
                AuraTooltipView {
                    name: aura.state.name.clone().unwrap_or_default(),
                    description: aura.description.clone().into(),
                    ..Default::default()
                },
            );
        }
        self.cast = current_cast(s, selected);
        let command = match &self.cast {
            Some(cast) => {
                let spell = self.spells.get(cast.spell);
                let name = spell.map_or("施法", |spell| {
                    self.names
                        .get(&spell.name)
                        .map_or(spell.name.as_str(), String::as_str)
                });
                let icon = spell
                    .and_then(|spell| spell.icon.as_deref())
                    .unwrap_or(r"Interface\Icons\INV_Misc_QuestionMark");
                format!(
                    "MythSurvivorsCast({}, {}, {}, {}, {})",
                    serde_json::to_string(&cast.owner_name).unwrap(),
                    serde_json::to_string(name).unwrap(),
                    serde_json::to_string(icon).unwrap(),
                    cast.remaining,
                    cast.total
                )
            }
            None => "MythSurvivorsCast(nil,nil,nil,0,1)".into(),
        };
        script.hosted(host, |script| {
            if changed {
                script.fire_event("PLAYER_AURAS_CHANGED", vec![]);
            }
            if let Err(error) =
                script.run(&format!("MythSurvivorsRefreshBuffDurations(); {command}"))
            {
                errors.push(error.to_string());
            }
        });
    }

    pub(super) fn stats(&self) -> Value {
        json!({"buff_backend":"original BuffFrame.xml/lua and GetPlayerBuff API", "buffs":self.auras.iter().map(|a| json!({"spell":a.state.spell_id,"name":a.state.name,"timed":a.state.duration>0.,"duration":a.state.duration})).collect::<Vec<_>>(), "cast":self.cast.as_ref().map(|c|json!({"owner":c.owner,"spell":c.spell,"remaining":c.remaining,"total":c.total,"fraction":1.-c.remaining/c.total})),"clock":"core snapshot remaining; no presentation countdown","shield_duration":"until shield breaks; no invented expiry"})
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn snapshot() -> Snapshot {
        let mut sim = survivors_core::Simulation::new(42);
        sim.command(survivors_core::Command::Start).unwrap();
        sim.snapshot()
    }
    #[test]
    fn aura_feed_uses_published_absorb_identity_and_real_duration() {
        let mut s = snapshot();
        s.hero.shield = 156.;
        s.hero.absorb_aura_spell_id = Some(SkillId::IceBarrier.definition().spell_id);
        s.racial.active_remaining = 6.;
        s.racial.duration = 10.;
        s.racial.damage_bonus = 0.15;
        let auras = player_auras(&s, 40.);
        assert_eq!(auras.len(), 2);
        assert!(auras[0].state.until_cancelled);
        assert_eq!(auras[0].state.duration, 0.);
        assert_eq!(auras[1].state.expiration_time, 46.);
        s.phase = Phase::Paused;
        assert_eq!(player_auras(&s, 40.)[1].state.expiration_time, 46.);
        s.hero.shield = 0.;
        s.hero.absorb_aura_spell_id = None;
        s.racial.active_remaining = 0.;
        assert!(player_auras(&s, 40.).is_empty());
        s.phase = Phase::Menu;
        s.hero.shield = 156.;
        assert!(player_auras(&s, 40.).is_empty());
    }
    #[test]
    fn shared_absorb_pool_does_not_invent_a_spell_identity() {
        let mut s = snapshot();
        s.class_id = survivors_core::ClassId::Warrior;
        s.hero.shield = 52.;
        s.hero.absorb_aura_spell_id = None;
        assert!(player_auras(&s, 0.).is_empty());
        // Identity belongs to the snapshot, even if a host changes class.
        s.hero.absorb_aura_spell_id = Some(SkillId::IceBarrier.definition().spell_id);
        let auras = player_auras(&s, 0.);
        assert_eq!(auras.len(), 1);
        assert_eq!(
            auras[0].state.spell_id,
            SkillId::IceBarrier.definition().spell_id
        );
        assert!(auras[0].state.until_cancelled);
        assert!(!auras[0].description.contains("再次施放"));
    }
    #[test]
    fn a_timed_shield_uses_its_occupied_buff_expiry_once() {
        let mut s = snapshot();
        s.hero.shield = 52.;
        let skill = SkillId::PowerWordShield;
        s.hero.absorb_aura_spell_id = Some(skill.definition().spell_id);
        s.class_buffs.push(survivors_core::ClassBuffSnapshot {
            skill,
            total: 12.,
            remaining: 5.,
            strength: 100.,
        });
        let auras = player_auras(&s, 40.);
        assert_eq!(auras.len(), 1);
        assert_eq!(auras[0].state.spell_id, skill.definition().spell_id);
        assert_eq!(auras[0].state.duration, 12.);
        assert_eq!(auras[0].state.expiration_time, 45.);
        assert!(!auras[0].state.until_cancelled);
    }
    #[test]
    fn stoneform_absorption_has_only_its_own_timed_aura() {
        let mut s = snapshot();
        s.class_id = survivors_core::ClassId::Priest;
        s.race_id = survivors_core::RaceId::Dwarf;
        s.racial.race_id = s.race_id;
        s.racial.definition = s.race_id.racial();
        s.racial.duration = 8.;
        s.racial.active_remaining = 5.;
        s.hero.shield = 75.;
        s.racial.shield_remaining = 75.;
        let auras = player_auras(&s, 20.);
        assert_eq!(auras.len(), 1);
        assert_eq!(auras[0].state.spell_id, s.racial.definition.spell_id);
        assert_eq!(auras[0].state.expiration_time, 25.);
        assert!(!auras[0].state.until_cancelled);
    }
    #[test]
    fn cast_feed_uses_caster_clock_without_extending_it_to_later_hazard_waves() {
        let mut sim = survivors_core::Simulation::new(42);
        sim.command(survivors_core::Command::Start).unwrap();
        sim.command(survivors_core::Command::Move(survivors_core::Vec2::new(
            1., 0.,
        )))
        .unwrap();
        for _ in 0..120 {
            sim.step(survivors_core::FIXED_DT);
        }
        let mut s = sim.snapshot();
        let enemy = s.enemies.first_mut().unwrap();
        enemy.boss = true;
        enemy.casting = Some(survivors_core::EnemyCastSnapshot {
            spell_id: 6524,
            remaining: 0.8,
            total: 1.6,
        });
        let id = enemy.id;
        s.enemy_hazards.push(survivors_core::EnemyHazardSnapshot {
            id: 9000,
            owner: id,
            boss_id: None,
            spell_id: 6524,
            position: enemy.position,
            direction: survivors_core::Vec2::new(0., 1.),
            shape: survivors_core::HazardShape::Circle { radius: 5. },
            remaining: 3.8,
            active_remaining: 0.,
            cast_time: 4.6,
            active: false,
            damage: 10.,
            safe: false,
        });
        let cast = current_cast(&s, None).unwrap();
        assert_eq!(cast.spell, 6524);
        assert_eq!(cast.remaining / cast.total, 0.5);
        s.phase = Phase::Paused;
        assert_eq!(current_cast(&s, None).unwrap().remaining, 0.8);
        s.enemies[0].casting = None;
        assert!(current_cast(&s, None).is_none());
        s.enemies[0].casting = Some(survivors_core::EnemyCastSnapshot {
            spell_id: 6524,
            remaining: 0.8,
            total: 1.6,
        });
        s.enemies[0].hp = 0.;
        assert!(current_cast(&s, None).is_none());
        s.enemies.clear();
        assert!(current_cast(&s, None).is_none());
    }
    #[test]
    #[ignore = "reads installed original FrameXML and local fonts"]
    fn stock_rune_buffs_follow_core_expiry_and_original_icons() {
        let mut ui = WowUi::new(Path::new("Data"), (1600, 900)).unwrap();
        let mut s = snapshot();
        s.runes.buffs = vec![
            survivors_core::RuneBuffSnapshot {
                kind: survivors_core::RuneKind::Speed,
                duration: 10.,
                remaining: 7.,
            },
            survivors_core::RuneBuffSnapshot {
                kind: survivors_core::RuneKind::Berserking,
                duration: 15.,
                remaining: 11.,
            },
        ];
        ui.update(&s, 0., (1600, 900));
        assert!(ui.backend.script.eval::<bool>("return BuffButton0:IsShown() and BuffButton1:IsShown() and not BuffButton2:IsShown()").unwrap());
        for (index, buff) in s.runes.buffs.iter().enumerate() {
            let icon = ui
                .status
                .spells
                .get(buff.kind.definition().spell_id)
                .unwrap()
                .icon
                .as_ref()
                .unwrap();
            let expected = icon.replace('/', "\\").to_lowercase();
            let actual = ui
                .backend
                .script
                .eval::<String>(&format!("return GetPlayerBuffTexture({index})"))
                .unwrap();
            assert_eq!(actual.replace('/', "\\").to_lowercase(), expected);
            assert_eq!(
                ui.backend
                    .script
                    .eval::<f64>(&format!("return GetPlayerBuffTimeLeft({index})"))
                    .unwrap(),
                f64::from(buff.remaining)
            );
        }
        ui.backend.script.run("GameTooltip:SetOwner(BuffButton0, 'ANCHOR_BOTTOMLEFT'); GameTooltip:SetPlayerBuff(0)").unwrap();
        assert!(ui
            .backend
            .script
            .eval::<String>("return GameTooltipTextLeft2:GetText()")
            .unwrap()
            .contains("60"));
        s.phase = Phase::Paused;
        for _ in 0..4 {
            ui.update(&s, 0.25, (1600, 900));
        }
        assert_eq!(
            ui.backend
                .script
                .eval::<f64>("return GetPlayerBuffTimeLeft(0)")
                .unwrap(),
            7.
        );
        s.runes.buffs.remove(0);
        ui.update(&s, 0., (1600, 900));
        assert!(ui
            .backend
            .script
            .eval::<bool>("return BuffButton0:IsShown() and not BuffButton1:IsShown()")
            .unwrap());
        assert_eq!(
            ui.backend
                .script
                .eval::<f64>("return GetPlayerBuffTimeLeft(0)")
                .unwrap(),
            11.
        );
        s.runes.buffs.clear();
        ui.update(&s, 0., (1600, 900));
        assert!(ui
            .backend
            .script
            .eval::<bool>("return not BuffButton0:IsShown()")
            .unwrap());
        assert!(ui.backend.errors.is_empty(), "{:?}", ui.backend.errors);
    }
    #[test]
    #[ignore = "reads installed original FrameXML and local fonts"]
    fn stock_buff_widgets_show_tooltips_and_freeze_duration_while_paused() {
        let mut ui = WowUi::new(Path::new("Data"), (1600, 900)).unwrap();
        let mut s = snapshot();
        s.hero.shield = 156.;
        s.hero.absorb_aura_spell_id = Some(SkillId::IceBarrier.definition().spell_id);
        s.racial.active_remaining = 6.;
        s.racial.duration = 10.;
        ui.update(&s, 0., (1600, 900));
        // Inspect the actual GPU draw list before Lua GetTop(), whose lazy
        // layout query would mask a missing host resolve-before-extract.
        let icon = ui.backend.texture_ids[&format!(
            r"0:interface\icons\{}",
            s.racial.definition.icon.to_lowercase()
        )];
        let top = ui
            .backend
            .draws
            .iter()
            .filter(|draw| draw.texture == icon)
            .map(|draw| {
                draw.corners
                    .iter()
                    .map(|p| p[1])
                    .fold(f32::INFINITY, f32::min)
            })
            .fold(f32::INFINITY, f32::min);
        assert!(
            (top - 13. * 900. / 768.).abs() < 0.01,
            "GPU buff top was {top}"
        );
        assert!(ui.backend.script.eval::<bool>("return BuffFrame:IsShown() and BuffButton0:IsShown() and BuffButton1:IsShown() and not BuffButton2:IsShown()").unwrap());
        assert!(ui
            .backend
            .script
            .eval::<bool>(
                "return not BuffButton0Duration:IsShown() and BuffButton1Duration:IsShown()"
            )
            .unwrap());
        assert_eq!(
            ui.backend
                .script
                .eval::<f64>("return GetPlayerBuffTimeLeft(1)")
                .unwrap(),
            6.
        );
        assert!(
            (ui.backend
                .script
                .eval::<f64>("return BuffButton0:GetTop()")
                .unwrap()
                - 755.)
                .abs()
                < 0.01
        );
        ui.backend.script.hosted(&mut ui.backend.host, |script| {
            script.fire_event("UNIT_LEVEL", vec![ScriptValue::Str("target".into())]);
            script.run("TemporaryEnchantFrame:ClearAllPoints(); TemporaryEnchantFrame:SetPoint('TOPRIGHT',UIParent,'TOPRIGHT',-175,-13)").unwrap();
        });
        // The source level-10 gate must not hide the cross-run talent entrance.
        assert!(!ui
            .backend
            .script
            .eval::<bool>("return TalentMicroButton:IsShown()")
            .unwrap());
        ui.update(&s, 0., (1600, 900));
        assert!(ui
            .backend
            .script
            .eval::<bool>("return TalentMicroButton:IsShown()")
            .unwrap());
        assert!(
            (ui.backend
                .script
                .eval::<f64>("return BuffButton0:GetTop()")
                .unwrap()
                - 755.)
                .abs()
                < 0.01
        );
        ui.backend.script.run("GameTooltip:SetOwner(BuffButton0, 'ANCHOR_BOTTOMLEFT'); GameTooltip:SetPlayerBuff(0)").unwrap();
        assert!(ui
            .backend
            .script
            .eval::<String>("return GameTooltipTextLeft2:GetText()")
            .unwrap()
            .contains("156"));
        s.phase = Phase::Paused;
        for _ in 0..4 {
            ui.update(&s, 0.25, (1600, 900));
        }
        assert_eq!(
            ui.backend
                .script
                .eval::<f64>("return GetPlayerBuffTimeLeft(1)")
                .unwrap(),
            6.
        );
        s.hero.shield = 0.;
        s.hero.absorb_aura_spell_id = None;
        s.racial.active_remaining = 0.;
        ui.update(&s, 0., (1600, 900));
        assert!(ui
            .backend
            .script
            .eval::<bool>("return not BuffButton0:IsShown() and not BuffButton1:IsShown()")
            .unwrap());
        assert!(ui.backend.errors.is_empty(), "{:?}", ui.backend.errors);
    }
}
