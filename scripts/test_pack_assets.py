"""Integrity checks for the build boundary; real MPQ round trips run separately."""
import hashlib
from pathlib import Path
import tempfile
import unittest

from pack_assets import validated_entries, virtual_path

TEST_ROOT = Path(__file__).resolve().parents[1] / "artifacts/asset-pipeline/tests"
TEST_ROOT.mkdir(parents=True, exist_ok=True)

class PackBoundaryTests(unittest.TestCase):
    def test_traversal_and_internal_metadata_cannot_enter_inventory(self):
        for path in (r"..\source", r"C:\source", r"\source", "a//b", r"Myth\AssetBundle.json", r"Myth\AssetInventory.json", "(listfile)"):
            with self.subTest(path=path), self.assertRaises(ValueError):
                virtual_path(path)

    def test_case_slash_aliases_cannot_shadow_members(self):
        with tempfile.TemporaryDirectory(dir=TEST_ROOT) as folder:
            source = Path(folder) / "sample"
            source.write_bytes(b"sample")
            row = {"path":r"Interface\Icon.blp", "staged_path":str(source), "bytes":6, "sha256":hashlib.sha256(b"sample").hexdigest()}
            with self.assertRaisesRegex(ValueError, "Duplicate"):
                validated_entries({"files":[row, {**row, "path":"interface/icon.blp"}]})

    def test_changed_staging_and_incomplete_scans_are_refused(self):
        with tempfile.TemporaryDirectory(dir=TEST_ROOT) as folder:
            source = Path(folder) / "sample"
            source.write_bytes(b"changed")
            row = {"path":"file.blp", "staged_path":str(source), "bytes":7, "sha256":hashlib.sha256(b"original").hexdigest()}
            with self.assertRaisesRegex(ValueError, "changed"):
                validated_entries({"files":[row]})
            for issue in ("errors", "missing_required"):
                with self.subTest(issue=issue), self.assertRaises(ValueError):
                    validated_entries({"files":[row], issue:["missing"]})


if __name__ == "__main__":
    unittest.main()
