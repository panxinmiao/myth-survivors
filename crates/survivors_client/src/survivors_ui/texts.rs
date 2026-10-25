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
            serde_json::from_str(include_str!("original-detail-zh-CN.json"))
                .expect("original detail catalog")
        })
        .get(key)
        .unwrap_or_else(|| panic!("unmapped original detail key: {key}"))
}

pub fn new_spell_description(choice: &survivors_core::UpgradeChoice, max_hp: f32) -> String {
    use survivors_core::{SkillId, SpellBehavior};
    let Some(skill) = choice.preview.as_ref() else {
        return choice.description_zh.clone();
    };
    let def = skill.id.definition();
    let number = |n: f32| {
        let s = format!("{n:.1}");
        s.trim_end_matches('0').trim_end_matches('.').to_owned()
    };
    let school = match skill.id {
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
        ("focus", String::new()),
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
    };
    if def.status == 1 {
        text.push_str(&substitute(
            detail("Slows them by {p}% for {d} sec."),
            &[
                ("p", number(def.status_amount * 100.)),
                ("d", number(def.status_duration)),
            ],
        ));
    } else if def.status == 2 {
        text.push_str(&substitute(
            detail("Roots them for {d} sec{boss}"),
            &[
                ("d", number(def.status_amount)),
                ("boss", detail("; bosses for a quarter as long.").into()),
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
