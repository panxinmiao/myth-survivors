//! Locale-aware source descriptions and card text presentation.
//! Runtime catalogs belong to survivors_i18n; numeric values remain core snapshots.

pub fn original(key: &str) -> &'static str {
    survivors_i18n::source(key)
}

pub fn slice(key: &str) -> &'static str {
    survivors_i18n::application(key)
}

pub fn detail(key: &str) -> &'static str {
    survivors_i18n::source(key)
}

pub fn substitute(template: &str, values: &[(&str, String)]) -> String {
    survivors_i18n::substitute(template, values)
}

pub fn provenance() -> serde_json::Value {
    let mut value = survivors_i18n::source_provenance();
    value["legacy_subset_provenance"] = serde_json::from_str(include_str!("source.json"))
        .expect("embedded original subset provenance");
    value["selected_locale"] = survivors_i18n::current_locale().code().into();
    let diagnostics = survivors_i18n::diagnostics();
    value["runtime_lookups"] = diagnostics.lookups.into();
    value["runtime_fallbacks"] = diagnostics.fallbacks.into();
    value["runtime_missing"] = diagnostics.missing.into();
    value
}

pub fn new_spell_description(choice: &survivors_core::UpgradeChoice, max_hp: f32) -> String {
    new_spell_description_in(survivors_i18n::current_locale(), choice, max_hp)
}

/// Explicit-locale entry keeps exports and parallel tests independent of the
/// application's selected language. The source snapshot is never translated or mutated.
pub fn new_spell_description_in(
    locale: survivors_i18n::Locale,
    choice: &survivors_core::UpgradeChoice,
    max_hp: f32,
) -> String {
    let detail = |key: &str| survivors_i18n::source_in(locale, key);
    use survivors_core::{ClassId, ReactiveDetailsSnapshot as Reactive, SkillId, SpellBehavior};
    let Some(skill) = choice.preview.as_ref() else {
        return match locale {
            survivors_i18n::Locale::ZhCn => choice.description_zh.clone(),
            survivors_i18n::Locale::EnUs => choice.description.clone(),
        };
    };
    let def = skill.id.definition();
    let number = |n: f32| {
        let s = format!("{n:.1}");
        s.trim_end_matches('0').trim_end_matches('.').to_owned()
    };
    let school = survivors_i18n::text_in(locale, &format!("combat.school.{}", skill.id.school()));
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
                (
                    "stack",
                    substitute(detail(" Stacks up to {cap} times on one enemy: bosses and elites take every stack first, then enemies not yet afflicted, then the rest."),
                        &[("cap", skill.dot_stack_cap.to_string())]),
                ),
            ],
        ),
        SpellBehavior::Chain => {
            let mut values = values.to_vec();
            values.push(("n", skill.target_count.saturating_sub(1).to_string()));
            substitute(detail("Strikes the nearest enemy within {range} yd for {hit}, then jumps to up to {n} more enemies within {r} yd of the last, 8% weaker with each jump."), &values)
        },
        SpellBehavior::Totem => {
            let does = substitute(detail("deals {hit} to every enemy within {r} yd of it"), &values);
            substitute(detail("Drops a totem beside you for {dur} sec once enemies are within 25 yd. Every {every} sec it {does}."), &[("dur",number(skill.duration)),("every",number(skill.tick_interval)),("does",does)])
        },
        SpellBehavior::Buff if def.status == 6 => substitute(
            detail("Heals you for {amount}, {share}% of your max health, {over}. Cast when you fall below 85% health."),
            &[("amount",number(skill.status_amount * max_hp)),("share",number(skill.status_amount * 100.)),("over",if skill.duration > 0. {substitute(detail("over {dur} sec"), &[("dur",number(skill.duration))])} else {detail("at once").into()})],
        ),
        SpellBehavior::Buff if def.status == 7 => substitute(
            detail("Absorbs the next {amount} damage you take, {share}% of your max health. Cast again once the shield breaks."),
            &[("amount",number(skill.absorb)),("share",number(skill.absorb / max_hp.max(1.) * 100.))],
        ),
        SpellBehavior::Buff if def.status == 12 => substitute(
            detail("Makes you immune to all damage for {dur} sec. Cast when you fall below 35% health."),
            &[("dur",number(skill.duration))],
        ),
        SpellBehavior::Buff if def.status == 9 => substitute(
            detail("Your cooldowns recover {p}% faster for {dur} sec.{in_fight}"),
            &[("p",number(skill.status_amount*100.)),("dur",number(skill.duration)),("in_fight",String::new())],
        ),
        SpellBehavior::Buff if def.status == 10 => substitute(
            detail("Your demons deal {d}% more damage for {dur} sec. Cast once enemies are within 30 yd and a demon fights for you."),
            &[("d",number(skill.status_amount*100.)),("dur",number(skill.duration))],
        ),
        SpellBehavior::Buff if def.status == 13 => substitute(
            detail("For {dur} sec, enemies that hit you in melee take {n} damage.{in_fight}"),
            &[("n",number(skill.status_amount)),("dur",number(skill.duration)),("in_fight",String::new())],
        ),
        SpellBehavior::Buff => substitute(
            detail("Increases all your damage by {p}% for {dur} sec.{in_fight}"),
            &[
                ("p", number(skill.status_amount * 100.)),
                ("dur", number(skill.duration)),
                ("in_fight", String::new()),
            ],
        ),
        SpellBehavior::Reactive if skill.id != SkillId::Bloodrage => {
            let mut fields = values.to_vec();
            fields.extend([("dmg",format!("{:.0}",skill.damage)),("iv",number(skill.cooldown)),("dur",number(skill.duration))]);
            let whom = if skill.target_count == 1 {detail("the nearest enemy").into()} else {
                substitute(detail("the {n} nearest enemies"), &values)
            };
            fields.push(("whom",whom));
            let template = match skill.reactive.as_ref().expect("core reactive details for source tooltip") {
                Reactive::Redemption {chance,..} => {
                    fields.push(("p",number(chance*100.)));
                    "Enemies you slay have a {p}% chance to burst in holy light, dealing {dmg} Holy damage to every enemy within {r} yd of the body. A burst's kills may set off one more. At most two bursts a second."
                },
                Reactive::HuntersMark {damage_increase,..} => {
                    fields.push(("p",number(damage_increase*100.)));
                    "Marks the toughest enemy within {range} yd: it takes {p}% more damage from everything. When it dies the mark explodes, dealing {dmg} Arcane damage to every enemy within {r} yd, at most once every {iv} sec, and a second later marks the next."
                },
                Reactive::SealFate {points_per_second,..} => {
                    fields.push(("per_sec",number(*points_per_second)));
                    "Your strikes build combo points, a critical strike two, at most {per_sec} a second. At 5 points a free Eviscerate strikes {whom} within {range} yd for {dmg} Physical damage, doubled against an enemy below 30% health. Bosses and elites are targeted first, then the most wounded below 30% health."
                },
                Reactive::Lightwell {summon_range,..} => {
                    fields.push(("near",number(*summon_range)));
                    "Every {iv} sec, once enemies are within {near} yd, a Lightwell rises where you stand. For {dur} sec it strikes {whom} within {range} yd of it for {dmg} Holy damage every second."
                },
                Reactive::CallOfFlame => "Your totems explode in flame when they expire, dealing {dmg} Fire damage to every enemy within {r} yd of them, at most once every {iv} sec.",
                Reactive::SoulFire {shard_interval,..} => {
                    fields.push(("secs",number(*shard_interval)));
                    "Your kills gather soul shards, at most one every {secs} sec. At 5 shards a free Soulfire strikes {whom} within {range} yd for {dmg} Fire damage."
                },
                Reactive::FaerieFire {hit_fraction,targets_per_hit,per_second} => {
                    fields.extend([("p",number(hit_fraction*100.)),("arcs",targets_per_hit.to_string()),("per_sec",number(*per_second))]);
                    "Marks {whom} within {range} yd, a boss or an elite first. Your hits on a marked enemy arc {p}% of their damage, up to {dmg}, as Nature damage to the {arcs} enemies nearest it within {r} yd, at most {per_sec} times a second for each mark. When a marked enemy dies, its mark moves to one nearby."
                },
            };
            substitute(detail(template), &fields)
        },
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
    let append = |text: &mut String, suffix: String| {
        if locale == survivors_i18n::Locale::EnUs
            && !text.is_empty()
            && !suffix.is_empty()
            && !text.ends_with(char::is_whitespace)
            && !suffix.starts_with(char::is_whitespace)
        {
            text.push(' ');
        }
        text.push_str(&suffix);
    };
    if def.status == 1 {
        append(
            &mut text,
            substitute(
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
            ),
        );
    } else if def.status == 2 {
        append(
            &mut text,
            substitute(
                detail("Roots them for {d} sec{boss}"),
                &[
                    ("d", number(skill.status_amount)),
                    ("boss", detail("; bosses for a quarter as long.").into()),
                ],
            ),
        );
    } else if def.status == 3 {
        append(
            &mut text,
            substitute(
                detail("Stuns them for {d} sec{boss}"),
                &[
                    ("d", number(skill.status_amount)),
                    (
                        "boss",
                        survivors_i18n::text_in(locale, "punctuation.sentence_end").into(),
                    ),
                ],
            ),
        );
    } else if def.status == 5 {
        append(
            &mut text,
            substitute(
                detail("Heals you for {p}% of the damage dealt."),
                &[("p", number(skill.status_amount * 100.))],
            ),
        );
    } else if def.status == 11 {
        append(
            &mut text,
            substitute(
                detail("Enemies hit deal {p}% less damage for {d} sec."),
                &[
                    ("p", number(skill.status_amount * 100.)),
                    ("d", number(skill.status_duration)),
                ],
            ),
        );
    }
    if choice.damage_bonus > 0. {
        let bonus = if skill.id == SkillId::IceBarrier {
            (1. + choice.damage_bonus).sqrt() - 1.
        } else {
            choice.damage_bonus
        };
        append(
            &mut text,
            substitute(
                survivors_i18n::text_in(locale, "combat.bonus_line"),
                &[
                    ("p", format!("{:.0}", bonus * 100.)),
                    (
                        "stat",
                        survivors_i18n::text_in(
                            locale,
                            if skill.id == SkillId::IceBarrier {
                                "combat.bonus.absorb"
                            } else {
                                "combat.bonus.damage"
                            },
                        )
                        .into(),
                    ),
                ],
            ),
        );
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
        described_skill_in(survivors_i18n::Locale::ZhCn, skill)
    }

    fn described_skill_in(locale: survivors_i18n::Locale, skill: SkillSnapshot) -> String {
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
        new_spell_description_in(locale, &choice, 280.)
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
    fn every_class_new_spell_card_resolves_the_original_description_template() {
        // Reactive parameter payloads have their own explicit cases below.
        // This covers every other selectable spell, including physical/Holy/
        // Nature/Shadow schools and non-damaging heals, pets and buffs.
        for id in SkillId::ALL {
            if id.definition().behavior == survivors_core::SpellBehavior::Reactive {
                continue;
            }
            let text = described_skill(warrior_preview(id));
            assert!(!text.trim().is_empty(), "{id:?}");
            assert!(!text.contains('{') && !text.contains('}'), "{id:?}: {text}");
            assert!(!text.contains("must use"), "{id:?}: {text}");
        }
    }

    #[test]
    fn source_spell_descriptions_can_render_english_without_changing_the_snapshot() {
        let skill = warrior_preview(SkillId::Fireball);
        let original = format!("{skill:?}");
        let zh = described_skill_in(survivors_i18n::Locale::ZhCn, skill.clone());
        let en = described_skill_in(survivors_i18n::Locale::EnUs, skill.clone());
        assert!(zh.contains("火焰伤害"));
        assert!(en.contains("Fire damage"), "{en}");
        assert!(!en.contains('{') && !en.contains('}'), "{en}");
        assert_eq!(format!("{skill:?}"), original);
        assert_ne!(zh, en);
    }

    #[test]
    fn reactive_and_buff_source_descriptions_use_effective_rule_parameters() {
        use survivors_core::ReactiveDetailsSnapshot as R;
        let rows = [
            (
                SkillId::Redemption,
                R::Redemption {
                    chance: 0.17,
                    per_second: 2.,
                    max_chain_depth: 2,
                },
                "17%",
            ),
            (
                SkillId::HuntersMark,
                R::HuntersMark {
                    damage_increase: 0.33,
                    retarget_delay: 1.,
                },
                "33%",
            ),
            (
                SkillId::SealFate,
                R::SealFate {
                    points: 5,
                    critical_points: 2,
                    points_per_second: 2.7,
                    execute_threshold: 0.3,
                    execute_multiplier: 2.,
                },
                "2.7",
            ),
            (
                SkillId::Lightwell,
                R::Lightwell {
                    summon_range: 29.,
                    pulse_interval: 1.,
                    max_instances: 3,
                },
                "29",
            ),
            (SkillId::CallOfFlame, R::CallOfFlame, "21.8"),
            (
                SkillId::SoulFire,
                R::SoulFire {
                    shards: 5,
                    shard_interval: 1.3,
                    projectile_speed: 24.,
                },
                "1.3",
            ),
            (
                SkillId::FaerieFire,
                R::FaerieFire {
                    hit_fraction: 0.91,
                    targets_per_hit: 2,
                    per_second: 4.,
                },
                "91%",
            ),
        ];
        for (id, reactive, needle) in rows {
            let mut skill = warrior_preview(id);
            skill.reactive = Some(reactive);
            let text = described_skill(skill);
            assert!(
                !text.contains('{') && !text.contains("must use"),
                "{id:?}: {text}"
            );
            // Damage is rounded to an integer by the original template.
            let needle = if id == SkillId::CallOfFlame {
                "22"
            } else {
                needle
            };
            assert!(text.contains(needle), "{id:?}: {text}");
        }
        for id in [
            SkillId::AdrenalineRush,
            SkillId::DemonicEmpowerment,
            SkillId::Thorns,
        ] {
            let mut skill = warrior_preview(id);
            skill.status_amount = 0.53;
            let text = described_skill(skill);
            assert!(!text.contains('{'), "{id:?}: {text}");
            assert!(
                text.contains(if id == SkillId::Thorns { "0.5" } else { "53%" }),
                "{id:?}: {text}"
            );
        }
        let mut heal = warrior_preview(SkillId::HolyLight);
        heal.duration = 0.;
        assert!(!described_skill(heal).contains("0秒"));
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
    fn stacking_dot_copy_uses_the_rule_snapshot_cap_including_rend() {
        let mut dot = warrior_preview(SkillId::Corruption);
        dot.dot_stack_cap = 4;
        assert!(described_skill(dot).contains("最多叠加4次"));
        let mut rend = warrior_preview(SkillId::Rend);
        rend.dot_stack_cap = 4;
        assert!(described_skill(rend).contains("最多叠加4次"));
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
