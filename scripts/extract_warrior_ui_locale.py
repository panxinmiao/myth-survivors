"""Reproduce the Warrior/Duskwood UI subset from the pinned original PE.

Read-only input: this never starts the client or touches its saves. PE validates
the complete SHA before accepting the embedded zh-CN catalog at raw 0x728F50D.
Usage: python scripts/extract_warrior_ui_locale.py --check
"""
import argparse
import hashlib
import json
from pathlib import Path

from extract_original_equipment import EXPECTED_SHA, PE


ROOT = Path(__file__).resolve().parents[1]
DEST = ROOT / "crates/survivors_client/src/survivors_ui/warrior-detail-zh-CN.json"
KEYS = [
    "class.warrior.name", "class.warrior.blurb",
    "zone.duskwood.name", "zone.duskwood.subtitle", "zone.duskwood.blurb",
    *[f"ability.{name}.name" for name in (
        "cleave", "whirlwind", "thunder_clap", "mortal_strike", "execute",
        "demo_shout", "battle_shout", "bloodthirst", "rend", "shield_slam", "bloodrage")],
    "the nearest enemy",
    "the {n} nearest enemies",
    " Bosses and elites are targeted first.",
    "Strikes the nearest enemy within {range} yd for {hit}.{focus}",
    "Strikes up to {n} enemies within {range} yd for {hit} each.{focus}",
    "Strikes {enemies} within {range} yd for {hit}, doubled to {dmg} against an enemy below 30% health. Bosses and elites are targeted first, then the most wounded below 30% health.",
    "Afflicts {targets} within {range} yd{whom}: {total} {school} damage over {secs} sec, in {ticks} ticks.{stack}",
    "Increases all your damage by {p}% for {dur} sec.{in_fight}",
    "Stuns them for {d} sec{boss}",
    "Heals you for {p}% of the damage dealt.",
    "Enemies hit deal {p}% less damage for {d} sec.",
    "Each of your hits fills {rage} rage, at most {per_sec} a second. At 100 rage you erupt, dealing {dmg} Physical damage to every enemy within {r} yd, at most once every {iv} sec. Rage drains when you stop fighting.",
]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--exe", type=Path, default=ROOT.parent / "azeroth-client-reference/AzerothSurvivors.exe")
    parser.add_argument("--output", type=Path, default=DEST)
    parser.add_argument("--check", action="store_true", help="compare without writing")
    args = parser.parse_args()
    pe = PE(args.exe)
    source = pe.catalogs()["zh-CN"]
    selected = {key: source[key] for key in KEYS}
    data = (json.dumps(selected, ensure_ascii=False, indent=2) + "\n").encode("utf8")
    evidence = {
        "source_sha256": EXPECTED_SHA,
        "source_catalog_raw_offset": "0x728f50d",
        "locale": "zh-CN",
        "extractor": "scripts/extract_warrior_ui_locale.py",
        "key_count": len(selected),
        "output_sha256": hashlib.sha256(data).hexdigest(),
        "numeric_values": "Supplied by authoritative SkillSnapshot, not stored in these templates.",
        "runtime_contract": {
            "execute": "2x below 30 percent HP; boss/elite/awake guardian priority, then low-HP target priority",
            "rend": "Uses effective periodic_ticks and duration, including duration bonuses and DoT haste",
            "battle_shout": "Uses effective status_amount including equipment buff strength",
            "demoralizing_shout": "Uses effective status_duration including talents",
            "bloodrage": "Source 145965364..3d2: 2 per primary hit; rate 100/effective cooldown, max rage 100",
        },
    }
    evidence_data = (json.dumps(evidence, ensure_ascii=False, indent=2) + "\n").encode("utf8")
    evidence_path = args.output.with_name("warrior-detail-source.json")
    if args.check:
        assert args.output.read_bytes() == data, "Warrior locale drift"
        assert evidence_path.read_bytes() == evidence_data, "Warrior locale provenance drift"
    else:
        args.output.parent.mkdir(parents=True, exist_ok=True)
        args.output.write_bytes(data)
        evidence_path.write_bytes(evidence_data)
    print(json.dumps({"source_sha256": pe.sha, "key_count": len(selected), "verified": args.check}))


if __name__ == "__main__":
    main()
