//! Exact original-client strings and explicit slice-only fallback copy.
//! Source identity and original keys are recorded in source.json.

use std::{collections::BTreeMap, sync::OnceLock};

pub fn original(key: &str) -> &'static str {
    static CATALOG: OnceLock<BTreeMap<String, String>> = OnceLock::new();
    CATALOG
        .get_or_init(|| {
            serde_json::from_str(include_str!("original-zh-CN.json"))
                .expect("embedded original UI catalog")
        })
        .get(key)
        .unwrap_or_else(|| panic!("unmapped original-client UI key: {key}"))
}

pub fn slice(key: &str) -> &'static str {
    static CATALOG: OnceLock<BTreeMap<String, String>> = OnceLock::new();
    CATALOG
        .get_or_init(|| {
            serde_json::from_str(include_str!("slice-zh-CN.json"))
                .expect("embedded slice UI catalog")
        })
        .get(key)
        .unwrap_or_else(|| panic!("unmapped slice UI key: {key}"))
}

pub fn substitute(template: &str, values: &[(&str, String)]) -> String {
    values
        .iter()
        .fold(template.to_owned(), |text, (key, value)| {
            text.replace(&format!("{{{key}}}"), value)
        })
}

pub fn provenance() -> serde_json::Value {
    serde_json::from_str(include_str!("source.json")).expect("embedded UI provenance")
}

/// Original embedded locale strings. Numeric substitutions are always supplied
/// by the simulation snapshot, never by the client-side description catalog.
pub fn detail(key: &str) -> &'static str {
    static CATALOG: OnceLock<BTreeMap<String, String>> = OnceLock::new();
    CATALOG
        .get_or_init(|| {
            let mut catalog: BTreeMap<String, String> =
                serde_json::from_str(include_str!("original-detail-zh-CN.json"))
                    .expect("original detail catalog");
            let warrior: BTreeMap<String, String> =
                serde_json::from_str(include_str!("warrior-detail-zh-CN.json"))
                    .expect("source Warrior detail catalog");
            for (key, value) in warrior {
                if let Some(previous) = catalog.insert(key.clone(), value.clone()) {
                    assert_eq!(previous, value, "conflicting source locale: {key}");
                }
            }
            catalog
        })
        .get(key)
        .unwrap_or_else(|| panic!("unmapped original detail key: {key}"))
}

pub fn new_spell_description(choice: &survivors_core::UpgradeChoice, max_hp: f32) -> String {
    use survivors_core::{ClassId, SkillId, SpellBehavior};
    let Some(skill) = choice.preview.as_ref() else {
        return choice.description_zh.clone();
    };
    let def = skill.id.definition();
    let number = |n: f32| {
        let s = format!("{n:.1}");
        s.trim_end_matches('0').trim_end_matches('.').to_owned()
    };
    let school = match skill.id {
        id if id.class_id() == ClassId::Warrior => "物理",
        SkillId::Fireball
        | SkillId::FireBlast
        | SkillId::Flamestrike
        | SkillId::Pyroblast
        | SkillId::BlastWave => "火焰",
        SkillId::ArcaneMissiles | SkillId::ArcaneExplosion | SkillId::Polymorph => "奥术",
        _ => "冰霜",
    };
    let hit = substitute(
        detail("{dmg} {school} damage"),
        &[
            ("dmg", format!("{:.0}", skill.damage)),
            ("school", school.into()),
        ],
    );
    let values = [
        ("range", number(skill.range)),
        ("r", number(skill.radius)),
        ("cone", number(skill.range)),
        ("n", skill.target_count.to_string()),
        ("hit", hit),
        (
            "focus",
            if skill.id.class_id() == ClassId::Warrior {
                detail(" Bosses and elites are targeted first.").into()
            } else {
                String::new()
            },
        ),
        ("mark", String::new()),
        (
            "targets",
            if skill.target_count == 1 {
                detail("the healthiest enemy").to_owned()
            } else {
                substitute(
                    detail("the {n} healthiest enemies"),
                    &[("n", skill.target_count.to_string())],
                )
            },
        ),
    ];
    let mut text = match def.behavior {
        SpellBehavior::Barrier => substitute(
            detail(
                "Absorbs the next {amount} damage you take, {share}% of your max health. Cast again once the shield breaks.",
            ),
            &[
                ("amount", format!("{:.0}", skill.absorb)),
                (
                    "share",
                    format!("{:.0}", skill.absorb / max_hp.max(1.) * 100.),
                ),
            ],
        ),
        SpellBehavior::Polymorph => substitute(
            detail(
                "Your spells have a {p}% chance to turn the enemy they hit into a sheep, at most one every {iv} sec and {sheep} at once. Bosses and guardians are immune. A sheep wanders harmlessly for {secs} sec, and the next hit on it pops it in an arcane burst of {pop}% of its maximum health, up to {dmg}, on every enemy within {r} yd.",
            ),
            &[
                ("p", number(skill.proc_chance * 100.)),
                ("iv", number(skill.cooldown)),
                ("sheep", "3".into()),
                ("secs", "10".into()),
                ("pop", "15".into()),
                ("dmg", format!("{:.0}", skill.damage)),
                ("r", number(skill.radius)),
            ],
        ),
        SpellBehavior::GroundArea => {
            let ticks = (skill.duration / skill.tick_interval.max(0.001))
                .round()
                .max(1.);
            substitute(
                detail(
                    "{place}: every enemy within {r} yd of that spot takes {tick} {school} damage every {every} sec for {dur} sec, {total} in all.",
                ),
                &[
                    (
                        "place",
                        substitute(
                            detail("Lands on the thickest group of enemies within {range} yd"),
                            &values,
                        ),
                    ),
                    ("r", number(skill.radius)),
                    ("tick", format!("{:.0}", skill.damage)),
                    ("school", school.into()),
                    ("every", number(skill.tick_interval)),
                    ("dur", number(skill.duration)),
                    ("total", format!("{:.0}", skill.damage * ticks)),
                ],
            )
        }
        SpellBehavior::SelfArea => substitute(
            detail("Hits every enemy within {r} yd of you for {hit}."),
            &values,
        ),
        SpellBehavior::Cone => substitute(
            detail("Hits every enemy in a {cone} yd cone in front of you for {hit}."),
            &values,
        ),
        SpellBehavior::RepeatedTargets if skill.id == SkillId::ArcaneMissiles => substitute(
            detail(
                "Fires {n} missiles at random enemies within {range} yd for {hit} each, all of them at bosses and elites when any are near. With few enemies near, several can hit the same one.",
            ),
            &values,
        ),
        SpellBehavior::RepeatedTargets => substitute(
            detail(if skill.target_count == 1 {
                "Strikes a random enemy within {range} yd for {hit}."
            } else {
                "Strikes up to {n} enemies within {range} yd for {hit} each.{focus}"
            }),
            &values,
        ),
        SpellBehavior::Projectile => substitute(
            detail(if skill.target_count == 1 {
                "Strikes the nearest enemy within {range} yd for {hit}.{focus}"
            } else {
                "Strikes up to {n} enemies within {range} yd for {hit} each.{focus}"
            }),
            &values,
        ),
        SpellBehavior::Melee => substitute(
            detail(if skill.target_count == 1 {
                "Strikes the nearest enemy within {range} yd for {hit}.{focus}"
            } else {
                "Strikes up to {n} enemies within {range} yd for {hit} each.{focus}"
            }),
            &values,
        ),
        SpellBehavior::Execute => {
            let mut values = values.to_vec();
            values.push((
                "enemies",
                if skill.target_count == 1 {
                    detail("the nearest enemy").into()
                } else {
                    substitute(detail("the {n} nearest enemies"), &values)
                },
            ));
            values.push(("dmg", format!("{:.0}", skill.damage * 2.)));
            substitute(
                detail(
                    "Strikes {enemies} within {range} yd for {hit}, doubled to {dmg} against an enemy below 30% health. Bosses and elites are targeted first, then the most wounded below 30% health.",
                ),
                &values,
            )
        }
        SpellBehavior::TargetDot => substitute(
            detail(
                "Afflicts {targets} within {range} yd{whom}: {total} {school} damage over {secs} sec, in {ticks} ticks.{stack}",
            ),
            &[
                ("range", number(skill.range)),
                (
                    "targets",
                    if skill.target_count == 1 {
                        detail("the nearest enemy").into()
                    } else {
                        substitute(detail("the {n} nearest enemies"), &values)
                    },
                ),
                ("whom", String::new()),
                (
                    "total",
                    format!("{:.0}", skill.damage * skill.periodic_ticks as f32),
                ),
                ("school", school.into()),
                ("secs", number(skill.duration)),
                ("ticks", skill.periodic_ticks.to_string()),
                // The current Rend runtime refreshes its own bleed; it must
                // not advertise the unrelated stacking-DoT template.
                (
                    "stack",
                    detail(" Bosses and elites are targeted first.").into(),
                ),
            ],
        ),
        SpellBehavior::Buff => substitute(
            detail("Increases all your damage by {p}% for {dur} sec.{in_fight}"),
            &[
                ("p", number(skill.status_amount * 100.)),
                ("dur", number(skill.duration)),
                ("in_fight", String::new()),
            ],
        ),
        SpellBehavior::Reactive => substitute(
            detail(
                "Each of your hits fills {rage} rage, at most {per_sec} a second. At 100 rage you erupt, dealing {dmg} Physical damage to every enemy within {r} yd, at most once every {iv} sec. Rage drains when you stop fighting.",
            ),
            &[
                // Source 145965364..3d2: two rage per primary hit, rate
                // 100 / effective cooldown. Cooldown is supplied by core.
                ("rage", "2".into()),
                ("per_sec", number(100. / skill.cooldown)),
                ("dmg", format!("{:.0}", skill.damage)),
                ("r", number(skill.radius)),
                ("iv", number(skill.cooldown)),
            ],
        ),
    };
    if def.status == 1 {
        text.push_str(&substitute(
            detail("Slows them by {p}% for {d} sec."),
            &[
                ("p", number(skill.status_amount * 100.)),
                (
                    "d",
                    number(if skill.id.class_id() == ClassId::Warrior {
                        skill.status_duration
                    } else {
                        def.status_duration
                    }),
                ),
            ],
        ));
    } else if def.status == 2 {
        text.push_str(&substitute(
            detail("Roots them for {d} sec{boss}"),
            &[
                ("d", number(skill.status_amount)),
                ("boss", detail("; bosses for a quarter as long.").into()),
            ],
        ));
    } else if def.status == 3 {
        text.push_str(&substitute(
            detail("Stuns them for {d} sec{boss}"),
            &[("d", number(skill.status_amount)), ("boss", "。".into())],
        ));
    } else if def.status == 5 {
        text.push_str(&substitute(
            detail("Heals you for {p}% of the damage dealt."),
            &[("p", number(skill.status_amount * 100.))],
        ));
    } else if def.status == 11 {
        text.push_str(&substitute(
            detail("Enemies hit deal {p}% less damage for {d} sec."),
            &[
                ("p", number(skill.status_amount * 100.)),
                ("d", number(skill.status_duration)),
            ],
        ));
    }
    if choice.damage_bonus > 0. {
        let bonus = if skill.id == SkillId::IceBarrier {
            (1. + choice.damage_bonus).sqrt() - 1.
        } else {
            choice.damage_bonus
        };
        text.push_str(&format!(
            "\n+{:.0}% {}",
            bonus * 100.,
            if skill.id == SkillId::IceBarrier {
                "吸收"
            } else {
                "伤害"
            }
        ));
    }
    text
}

/// Center the galley's actual bounds: center-aligned egui jobs already have
/// negative local x coordinates. Subtracting width/2 again shifts text outside
/// its card, especially mixed-color descriptions such as lifesteal.
pub fn card_text_geometry(
    p: &myth::egui::egui::Painter,
    rect: myth::egui::egui::Rect,
    text: &str,
    size: f32,
    all_numbers: bool,
) -> (
    myth::egui::egui::Pos2,
    std::sync::Arc<myth::egui::egui::Galley>,
) {
    use myth::egui::egui::{self, Color32, FontId, Pos2};
    let layout = |font_size| {
        let mut job = egui::text::LayoutJob::default();
        // Epaint rounds row widths to physical pixels; a fractional-point wrap
        // width may therefore produce a galley up to one physical pixel wider.
        // Reserve one physical pixel on either side before shaping rather than
        // accepting overflow or relying on clipping a glyph at the boundary.
        job.wrap.max_width = (rect.width() - 2. / p.ctx().pixels_per_point()).max(1.);
        job.halign = egui::Align::Center;
        for line in text.split_inclusive('\n') {
            let highlight = all_numbers || (line.starts_with('+') || line.starts_with('-'));
            for ch in line.chars() {
                let numeric = ch.is_ascii_digit() || matches!(ch, '+' | '-' | '%' | '.');
                job.append(
                    &ch.to_string(),
                    0.,
                    egui::TextFormat {
                        font_id: FontId::proportional(font_size),
                        color: if highlight && numeric {
                            Color32::from_rgb(43, 255, 78)
                        } else {
                            Color32::from_rgb(224, 218, 192)
                        },
                        ..Default::default()
                    },
                );
            }
        }
        p.layout_job(job)
    };
    let mut font_size = size;
    let mut galley = layout(font_size);
    while galley.size().y > rect.height() && font_size > size * 0.84 {
        font_size = (font_size - 0.5).max(size * 0.84);
        galley = layout(font_size);
    }
    (
        Pos2::new(
            rect.center().x - galley.rect.center().x,
            rect.top() - galley.rect.top(),
        ),
        galley,
    )
}

pub fn paint_card_text(
    p: &myth::egui::egui::Painter,
    rect: myth::egui::egui::Rect,
    text: &str,
    size: f32,
    all_numbers: bool,
) {
    let (position, galley) = card_text_geometry(p, rect, text, size, all_numbers);
    p.with_clip_rect(rect)
        .galley(position, galley, myth::egui::egui::Color32::WHITE);
}

#[cfg(test)]
mod tests {
    use super::*;
    use myth::egui::egui::{self, Color32, Pos2, Rect, Vec2};
    use survivors_core::{
        ClassId, Command, Config, RegionId, Simulation, SkillId, SkillSnapshot, UpgradeAction,
        UpgradeChoice, UpgradeKind, UpgradeRarity,
    };

    fn described_skill(skill: SkillSnapshot) -> String {
        let choice = UpgradeChoice {
            kind: UpgradeKind::Skill(skill.id),
            title: skill.id.name().into(),
            description: String::new(),
            title_zh: skill.id.definition().name_zh.into(),
            description_zh: "must use the recovered description".into(),
            rarity: UpgradeRarity::Common,
            action: UpgradeAction::LearnSkill,
            current_level: 0,
            next_level: 1,
            max_level: 10,
            damage_bonus: 0.,
            preview: Some(skill),
            trait_effects: vec![],
        };
        new_spell_description(&choice, 280.)
    }

    fn warrior_preview(id: SkillId) -> SkillSnapshot {
        let mut sim = Simulation::with_config(
            71,
            Config::for_content(ClassId::Warrior, RegionId::Duskwood),
        );
        sim.command(Command::Start).unwrap();
        // Begin with a real core snapshot so added fields cannot silently be
        // omitted in the display fixture. Vary the effect payload deliberately
        // to ensure descriptions use the snapshot rather than raw base values.
        let mut skill = sim.snapshot().skills[0].clone();
        let d = id.definition();
        skill.id = id;
        skill.damage = 21.84;
        skill.cooldown = 10.;
        skill.range = d.range;
        skill.radius = d.radius;
        skill.target_count = d.targets;
        skill.status_amount = d.status_amount;
        skill.status_duration = d.status_duration;
        skill.duration = 7.;
        skill.periodic_ticks = 7;
        skill.tick_interval = 1.;
        skill
    }

    #[test]
    fn every_warrior_new_card_has_complete_source_copy_and_physical_school() {
        for id in SkillId::WARRIOR {
            let text = described_skill(warrior_preview(id));
            assert!(!text.contains('{') && !text.contains('}'), "{id:?}: {text}");
            assert!(!text.contains("must use"), "{id:?}: {text}");
            assert!(
                !text.contains("冰霜") && !text.contains("奥术") && !text.contains("火焰"),
                "{id:?}: {text}"
            );
            if id != SkillId::BattleShout {
                assert!(text.contains("物理伤害"), "{id:?}: {text}");
            }
        }
    }

    #[test]
    fn warrior_copy_uses_effective_ticks_status_and_buff_values() {
        let mut bleed = warrior_preview(SkillId::Rend);
        assert!(described_skill(bleed.clone()).contains("7秒内分7跳造成153点物理伤害"));
        bleed.periodic_ticks = 14;
        bleed.tick_interval = 0.5;
        assert!(described_skill(bleed).contains("7秒内分14跳造成306点物理伤害"));

        let mut shout = warrior_preview(SkillId::BattleShout);
        shout.status_amount = 0.63;
        shout.duration = 13.2;
        assert_eq!(
            described_skill(shout),
            "使你的所有伤害提高63%，持续13.2秒。"
        );

        let mut demo = warrior_preview(SkillId::DemoralizingShout);
        demo.status_duration = 9.;
        assert!(described_skill(demo).contains("伤害降低35%，持续9秒"));
        let heal = described_skill(warrior_preview(SkillId::Bloodthirst));
        assert!(heal.contains("按造成伤害的50%治疗你"));
        let shield = described_skill(warrior_preview(SkillId::ShieldSlam));
        assert!(shield.contains("昏迷1.5秒"));
        assert!(!shield.contains("吸收") && !shield.contains("护盾"));
        let slow = described_skill(warrior_preview(SkillId::ThunderClap));
        assert!(slow.contains("减速50%，持续3秒"));
    }

    #[test]
    fn execute_threshold_and_bloodrage_budget_match_recovered_runtime() {
        let mut execute = warrior_preview(SkillId::Execute);
        execute.damage = 163.8;
        let text = described_skill(execute);
        assert!(text.contains("164点物理伤害") && text.contains("低于30%的敌人翻倍为328"));
        assert!(text.contains("优先攻击首领和精英"));
        let mut rage = warrior_preview(SkillId::Bloodrage);
        rage.damage = 203.;
        let text = described_skill(rage.clone());
        assert!(text.contains("每次命中积累2点怒气，每秒最多10点"));
        assert!(text.contains("9码内的所有敌人造成203点物理伤害，每10秒最多一次"));
        rage.cooldown = 5.;
        assert!(described_skill(rage).contains("每秒最多20点"));
    }

    #[test]
    fn source_stat_names_remain_paper_while_only_bonus_numbers_are_green() {
        let ctx = egui::Context::default();
        crate::ui::configure(&ctx);
        let _ = ctx.run_ui(egui::RawInput::default(), |root| {
            let text = "对22码内的敌人造成157点火焰伤害。\n+18% 伤害";
            let (_, galley) = card_text_geometry(
                root.painter(),
                Rect::from_min_size(Pos2::ZERO, Vec2::new(300., 120.)),
                text,
                18.,
                false,
            );
            for section in &galley.job.sections {
                let part = &galley.job.text[section.byte_range.clone()];
                let in_bonus = section.byte_range.start > text.find('\n').unwrap();
                let number = part
                    .chars()
                    .all(|ch| ch.is_ascii_digit() || matches!(ch, '+' | '%' | '-' | '.'));
                assert_eq!(
                    section.format.color,
                    if in_bonus && number {
                        Color32::from_rgb(43, 255, 78)
                    } else {
                        Color32::from_rgb(224, 218, 192)
                    }
                );
            }
        });
    }
}
