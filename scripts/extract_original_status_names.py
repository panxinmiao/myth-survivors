"""Read-only, exact-SHA source ability names for the status/cast HUD."""
import json
import os
from pathlib import Path
from extract_original_equipment import PE

root = Path(__file__).resolve().parents[1]
pe = PE(Path(os.environ.get("MYTH_SURVIVORS_REFERENCE_EXE", "AzerothSurvivors.exe")))
catalogs = pe.catalogs()
english, chinese = catalogs["en"], catalogs["zh-CN"]
keys = sorted(key for key in english if key.startswith("ability.") and key.endswith(".name") and key in chinese)
names = {english[key]: chinese[key] for key in keys}
target = root / "crates/survivors_client/src/presentation/wow_ui/cast-names-zh-CN.json"
target.write_text(json.dumps(names, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
proof = root / "artifacts/presentation-polish/status-names-source.json"
proof.parent.mkdir(parents=True, exist_ok=True)
proof.write_text(json.dumps({"sha256": pe.sha, "source": str(pe.path) if hasattr(pe, "path") else "AzerothSurvivors.exe", "keys": keys, "name_count": len(names), "fallback": "Unmapped enemy abilities retain original MPQ DBC name"}, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
print(f"Original status ability names: {len(names)}; SHA {pe.sha}")
