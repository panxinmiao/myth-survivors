"""Emit the class-owned Rust catalogs, without reading assets or executing a client.

The full extractor supplies the already decoded, SHA-bound records and helpers.
Mage/Warrior spell and talent schemas retain their separately audited extractors;
every resulting class uses the same directory and constant names at runtime.
"""
from pathlib import Path


def generate(root, out, extra_classes, quote, source_effect, primary_value):
    root = Path(root)
    content = root / "crates/survivors_core/src/content"
    generated = content / "generated"
    generated.mkdir(parents=True, exist_ok=True)
    header = [
        "// Generated from the fixed-SHA original client; evidence: content/classes-source.json.",
        "#![allow(clippy::excessive_precision)]",
    ]

    def write(path, rows):
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text("\n".join(rows) + "\n", encoding="utf8")

    def spell_record(spell):
        fields = [f"{name}: {quote(spell[name])}" for name in ("key", "name_zh", "icon")]
        fields += [f"{name}: {spell[name]}" for name in ("spell_id", "targets", "ticks", "status")]
        fields += [f"{name}: {float(spell[name])!r}" for name in (
            "damage", "cooldown", "range", "radius", "duration", "speed",
            "status_amount", "status_duration",
        )]
        fields += [f"behavior: SpellBehavior::{spell['behavior']}", f"upgrade_tags: &{spell['upgrade_tags']}"]
        return "SpellDefinition {" + ", ".join(fields) + "}"

    for cls in out["classes"]:
        directory = content / "classes" / cls["key"]
        if cls["key"] in extra_classes:
            spells = cls["spells"]
            rows = header + ["use crate::{SpellDefinition, SpellBehavior};",
                             f"pub const SPELLS: [SpellDefinition; {len(spells)}] = ["]
            rows += [spell_record(spell) + "," for spell in spells]
            rows.append("];")
            for auxiliary in out.get("auxiliary_spells", []):
                if auxiliary["class_key"] == cls["key"]:
                    rows.append(f"pub(crate) const {auxiliary['key'].upper()}: SpellDefinition = {spell_record(auxiliary)};")
            write(directory / "spells.rs", rows)

            nodes = cls["talents"]
            rows = header + ["use crate::TalentDefinition;",
                             f"pub const TALENTS: [TalentDefinition; {len(nodes)}] = ["]
            for node in nodes:
                value, note = primary_value(node)
                node["primary_value"], node["unresolved_projection"] = value, note
                prerequisite = next((n["index"] for n in nodes if n["key"] == node["prerequisite"]), None)
                fields = [f"{name}: {node[name]}" for name in ("index", "tree", "row", "column", "max_rank")]
                fields += [f"{name}: {quote(node[name])}" for name in ("key", "name_zh", "icon", "description_zh")]
                fields += ["prerequisite: " + (f"Some({prerequisite})" if prerequisite is not None else "None"),
                           f"primary_value: {float(value)!r}"]
                rows.append("TalentDefinition {" + ", ".join(fields) + "},")
            write(directory / "talents.rs", rows + ["];"])

        gear = cls["gear"]
        weapon_count = len(cls["weapons"])
        armor = [[next(g["display_id"] for g in gear if g["slot_index"] == slot and g["quality"] == quality)
                  for slot in range(8)] for quality in range(6)]
        weapons = [[next(g["display_id"] for g in gear if g["slot_index"] == 8 + weapon and g["quality"] == quality)
                    for quality in range(6)] for weapon in range(weapon_count)]
        names = [[next(g["name_zh"] for g in gear if g["slot_index"] == 8 + weapon and g["quality"] == quality)
                  for quality in range(6)] for weapon in range(weapon_count)]
        sets = [next(g["name_zh"] for g in gear if g["slot_index"] == 0 and g["quality"] == quality)
                for quality in range(6)]
        rows = header + [f"pub const ARMOR_DISPLAYS: [[u32; 8]; 6] = {armor};",
                         f"pub const WEAPON_DISPLAYS: [[u32; 6]; {weapon_count}] = {weapons};",
                         "pub const SET_NAMES: [&str; 6] = [" + ", ".join(quote(n) for n in sets) + "];",
                         f"pub const WEAPON_NAMES: [[&str; 6]; {weapon_count}] = [" + ", ".join(
                             "[" + ", ".join(quote(n) for n in values) + "]" for values in names) + "];",
                         "pub const WEAPON_BASE: &[&[(u8, f32)]] = &[" + ", ".join(
                             "&[" + ", ".join(f"({e['tag']}, {float(e['value'])!r})" for e in w["base_stats"]) + "]"
                             for w in cls["weapons"]) + "];"]
        write(directory / "gear.rs", rows)

        if cls["key"] in extra_classes and "spell_amulets" in out:
            necklaces = sorted((a for a in out["spell_amulets"] if a["class_key"] == cls["key"]),
                               key=lambda a: a["stable_index"])
            rows = header + [
                "use crate::{SpellAmuletDefinition, SpellAmuletProc, JewelryDefinition, JewelryKind, JewelryEffect, SourceEffect, SkillId};",
                f"pub const DEFINITIONS: [SpellAmuletDefinition; {len(necklaces)}] = [",
            ]
            for item in necklaces:
                modifiers = ", ".join(f"({e['modifier']}, {float(e['value'])!r})" for e in item["effects"] if e["tag"] == 37)
                rows.append(f"SpellAmuletDefinition {{ skill: SkillId::{item['variant']}, modifiers: &[{modifiers}], proc: SpellAmuletProc::None }},")
            rows += ["];", f"pub const JEWELRY: [JewelryDefinition; {len(necklaces)}] = ["]
            for item in necklaces:
                fields = ", ".join(f"{key}: {quote(item[key])}" for key in ("key", "name_en", "name_zh", "icon"))
                rows.append("JewelryDefinition {" + fields + ", kind: JewelryKind::Amulet, effect: JewelryEffect::Amulet, base_value: 1.0 },")
            rows += ["];", "pub const EFFECTS: &[(SkillId, &[SourceEffect])] = &["]
            for item in necklaces:
                rows.append(f"(SkillId::{item['variant']}, &[" + ", ".join(source_effect(e) for e in item["effects"]) + "]),")
            write(directory / "necklaces.rs", rows + ["];"])

    rows = ["// Generated exact source Effect payloads. Stable class and talent identities are preserved.",
            "use super::SourceEffect;", "pub const TALENT_EFFECTS: &[(u8, usize, &[SourceEffect])] = &["]
    for cls in out["classes"]:
        for node in cls["talents"]:
            rows.append(f"({cls['class_id']}, {node['index']}, &[" + ", ".join(source_effect(e) for e in node["effects"]) + "]),")
    write(generated / "talent_effects.rs", rows + ["];"])
