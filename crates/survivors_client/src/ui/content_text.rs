//! Presentation-only content labels. Stable core identities select text; the
//! original localized data remains a compatibility fallback, never an ID.
use std::{
    collections::BTreeSet,
    sync::{
        atomic::{AtomicU64, Ordering},
        Mutex,
    },
};
use survivors_core::{
    BossId, ClassId, GearId, JewelryId, JewelryKind, RegionId, SkillId, TalentDefinition,
};
use survivors_i18n::{current_locale, try_content_name_in, ContentKind, Locale};

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct FallbackSample {
    locale: Locale,
    key: String,
    reason: &'static str,
}
static FALLBACKS: AtomicU64 = AtomicU64::new(0);
static SAMPLES: Mutex<BTreeSet<FallbackSample>> = Mutex::new(BTreeSet::new());
const SAMPLE_LIMIT: usize = 128;

fn record(locale: Locale, key: &str, reason: &'static str) {
    FALLBACKS.fetch_add(1, Ordering::Relaxed);
    if let Ok(mut samples) = SAMPLES.lock() {
        if samples.len() < SAMPLE_LIMIT {
            samples.insert(FallbackSample {
                locale,
                key: key.chars().take(256).collect(),
                reason,
            });
        }
    }
}

pub fn diagnostics() -> serde_json::Value {
    let samples = SAMPLES
        .lock()
        .map(|samples| {
            samples.iter().map(|sample| {
        serde_json::json!({"locale":sample.locale.code(),"key":sample.key,"reason":sample.reason})
    }).collect::<Vec<_>>()
        })
        .unwrap_or_default();
    serde_json::json!({"fallback_lookups":FALLBACKS.load(Ordering::Relaxed),
        "sample_limit_reached":samples.len()>=SAMPLE_LIMIT,"samples":samples})
}

/// Unknown content remains readable. In particular, a newly reserved semantic
/// namespace is never drawn as a label or replaced with a guessed translation.
fn label_in<'a>(locale: Locale, kind: ContentKind, id: &str, original_zh: &'a str) -> &'a str {
    if let Some(label) = try_content_name_in(locale, kind, id) {
        return label;
    }
    record(
        locale,
        &survivors_i18n::content_key(kind, id),
        "original_chinese_field",
    );
    original_zh
}

pub fn class_name_in(locale: Locale, id: ClassId) -> &'static str {
    label_in(locale, ContentKind::Class, id.key(), id.name_zh())
}
pub fn class_name(id: ClassId) -> &'static str {
    class_name_in(current_locale(), id)
}
pub fn race_name(id: survivors_core::RaceId) -> &'static str {
    survivors_i18n::text(&format!("race.{}.name", id.key()))
}

pub fn race_description(id: survivors_core::RaceId) -> String {
    (1..=3)
        .filter_map(|line| {
            let key = format!("race.{}.line{line}", id.key());
            let text = survivors_i18n::lookup_in(current_locale(), &key);
            (text.origin != survivors_i18n::TextOrigin::Missing).then(|| format!("• {}", text.text))
        })
        .collect::<Vec<_>>()
        .join("\n")
}
pub fn region_name_in(locale: Locale, id: RegionId) -> &'static str {
    label_in(locale, ContentKind::Region, id.key(), id.name_zh())
}
pub fn region_name(id: RegionId) -> &'static str {
    region_name_in(current_locale(), id)
}
pub fn skill_name_in(locale: Locale, id: SkillId) -> &'static str {
    label_in(
        locale,
        ContentKind::Skill,
        id.definition().key,
        id.definition().name_zh,
    )
}
pub fn skill_name(id: SkillId) -> &'static str {
    skill_name_in(current_locale(), id)
}
pub fn boss_name_in(locale: Locale, id: BossId) -> &'static str {
    let key = format!("boss.{}.name", id.original_id());
    let lookup = survivors_i18n::lookup_in(locale, &key);
    if lookup.origin != survivors_i18n::TextOrigin::Missing {
        return lookup.text;
    }
    record(locale, &key, "original_chinese_field");
    id.name_zh()
}
pub fn boss_name(id: BossId) -> &'static str {
    boss_name_in(current_locale(), id)
}

pub fn talent_name_in(locale: Locale, class: ClassId, node: &TalentDefinition) -> &'static str {
    label_in(
        locale,
        ContentKind::Talent,
        &format!("{}.{}", class.key(), node.key),
        node.name_zh,
    )
}
pub fn talent_name(class: ClassId, node: &TalentDefinition) -> &'static str {
    talent_name_in(current_locale(), class, node)
}

/// The core still performs the source rank projection. Its rendered Chinese
/// description is an explicit migration fallback, not reparsed client math.
pub fn talent_description(class: ClassId, node: &TalentDefinition, rank: u8) -> String {
    note_untranslated(&format!("talent.{}.{}.description", class.key(), node.key));
    node.description(rank)
}

pub fn gear_name_in(locale: Locale, id: GearId) -> String {
    if let Some(label) = try_content_name_in(locale, ContentKind::Gear, &id.raw().to_string()) {
        return label.to_owned();
    }
    record(
        locale,
        &survivors_i18n::content_key(ContentKind::Gear, &id.raw().to_string()),
        "original_chinese_field",
    );
    id.display_name_zh()
}
pub fn gear_name(id: GearId) -> String {
    gear_name_in(current_locale(), id)
}

pub fn gear_slot_name(id: GearId) -> &'static str {
    let definition = id.definition();
    // Keep the established Chinese paper-doll labels (some source slot strings
    // use a different noun). English comes from the original slot namespace.
    if current_locale() == Locale::ZhCn {
        return definition.slot_name;
    }
    let key = format!("slot.{}", definition.inventory_slot);
    let result = survivors_i18n::lookup_in(current_locale(), &key);
    if result.origin != survivors_i18n::TextOrigin::Missing {
        return result.text;
    }
    record(current_locale(), &key, "original_chinese_field");
    definition.slot_name
}

pub fn jewelry_name_in(locale: Locale, id: JewelryId) -> &'static str {
    if let Some(label) = try_content_name_in(locale, ContentKind::Jewelry, id.key()) {
        return label;
    }
    let definition = id.definition();
    let (name, reason) = if locale == Locale::EnUs && !definition.name_en.is_empty() {
        (definition.name_en, "original_english_field")
    } else {
        (definition.name_zh, "original_chinese_field")
    };
    record(
        locale,
        &survivors_i18n::content_key(ContentKind::Jewelry, id.key()),
        reason,
    );
    name
}
pub fn jewelry_name(id: JewelryId) -> &'static str {
    jewelry_name_in(current_locale(), id)
}

pub fn quality_name(q: u8) -> &'static str {
    survivors_i18n::source(&format!("rarity.{q}"))
}
pub fn jewelry_kind_name(kind: JewelryKind) -> &'static str {
    survivors_i18n::source(match kind {
        JewelryKind::Ring => "Ring",
        JewelryKind::Trinket => "Trinket",
        JewelryKind::Amulet => "Amulet",
    })
}

/// Existing extracted codex records are keyed by original item/skill identity.
/// Only records not represented by the core retain their original JSON label.
pub fn codex_item_name(entry: &serde_json::Value) -> &str {
    let key = entry["key"].as_str().expect("source codex item identity");
    if let Some(id) = JewelryId::from_key(key) {
        return jewelry_name(id);
    }
    label_in(
        current_locale(),
        ContentKind::Jewelry,
        key,
        entry["name_zh"].as_str().expect("source codex item name"),
    )
}
pub fn codex_skill_name(entry: &serde_json::Value) -> &str {
    label_in(
        current_locale(),
        ContentKind::Skill,
        entry["skill_key"]
            .as_str()
            .expect("source codex skill identity"),
        entry["skill_name_zh"]
            .as_str()
            .expect("source codex skill name"),
    )
}

/// Audit prose that still uses legacy rendered Chinese. It is deliberately not
/// "translated" by modifying numbers or reverse-matching a display label.
pub fn note_untranslated(stable_key: &str) {
    if current_locale() == Locale::EnUs {
        record(Locale::EnUs, stable_key, "unmigrated_chinese_copy");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_class_region_and_selectable_skill_has_original_bilingual_catalog_coverage() {
        for locale in Locale::ALL {
            let mut bosses = BTreeSet::new();
            for id in ClassId::ALL {
                let label = try_content_name_in(locale, ContentKind::Class, id.key()).unwrap();
                assert_eq!(class_name_in(locale, id), label);
                if locale == Locale::ZhCn {
                    assert_eq!(label, id.name_zh());
                }
            }
            for id in RegionId::ALL {
                let label = try_content_name_in(locale, ContentKind::Region, id.key()).unwrap();
                assert_eq!(region_name_in(locale, id), label);
                if locale == Locale::ZhCn {
                    assert_eq!(label, id.name_zh());
                }
                for boss in survivors_core::Config::for_content(ClassId::Mage, id).bosses {
                    let key = format!("boss.{}.name", boss.id.original_id());
                    let expected = survivors_i18n::lookup_in(locale, &key);
                    assert_eq!(expected.origin, survivors_i18n::TextOrigin::Exact, "{key}");
                    assert_eq!(boss_name_in(locale, boss.id), expected.text, "{key}");
                    bosses.insert(boss.id.original_id());
                }
            }
            assert_eq!(bosses.len(), 60);
            for id in SkillId::ALL {
                let name =
                    try_content_name_in(locale, ContentKind::Skill, id.definition().key).unwrap();
                assert_eq!(skill_name_in(locale, id), name);
                if locale == Locale::ZhCn {
                    assert_eq!(name, id.definition().name_zh);
                }
            }
        }
    }

    #[test]
    fn unregistered_gear_and_talent_labels_keep_original_copy_without_semantic_key_leaks() {
        let gear = GearId::for_class(ClassId::Mage)[0];
        assert_eq!(gear_name_in(Locale::EnUs, gear), gear.display_name_zh());
        let node = &survivors_core::talents_for_class(ClassId::Mage)[0];
        assert_eq!(
            talent_name_in(Locale::EnUs, ClassId::Mage, node),
            node.name_zh
        );
        assert_eq!(
            label_in(Locale::EnUs, ContentKind::Gear, "new-id", "原名称"),
            "原名称"
        );
        let report = diagnostics();
        assert!(report["fallback_lookups"].as_u64().unwrap() > 0);
        assert!(report["samples"].as_array().unwrap().len() <= SAMPLE_LIMIT);
    }
}
