"""Build a deterministic, self-contained MPQ from asset_scan's verified staging.

StormLib is a build-time input only. The game continues using its existing Rust
reader; successful round-trip validation by that reader is required to publish.
"""
from __future__ import annotations

import argparse
import ctypes
import hashlib
import json
import os
from pathlib import Path
import subprocess

MARKER = r"Myth\AssetBundle.json"
INVENTORY = r"Myth\AssetInventory.json"
FORMAT = "myth-survivors-mpq-v1"


def digest(path: Path) -> str:
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def canonical_path(path: Path | str) -> Path:
    value = str(Path(path).resolve())
    if value.startswith("\\\\?\\UNC\\"):
        value = "\\\\" + value[8:]
    elif value.startswith("\\\\?\\"):
        value = value[4:]
    return Path(value)


def virtual_path(value: str) -> str:
    value = value.replace("/", "\\")
    if not value or any(part in ("", ".", "..") for part in value.split("\\")):
        raise ValueError(f"Unsafe MPQ path: {value!r}")
    if any(ord(c) < 32 or c in ':*?"<>|' for c in value):
        raise ValueError(f"Unsafe MPQ path: {value!r}")
    if value.casefold() in {MARKER.casefold(), INVENTORY.casefold(), "(listfile)", "(attributes)", "(signature)"}:
        raise ValueError(f"Reserved MPQ path: {value!r}")
    return value


def validated_entries(scan: dict) -> list[dict]:
    for name in ("errors", "missing_required"):
        if scan.get(name):
            raise ValueError(f"Scan contains {name}; inspect the scan before packing")
    result, seen = [], set()
    for row in scan["files"]:
        path = virtual_path(row["path"])
        key = path.casefold()
        if key in seen:
            raise ValueError(f"Duplicate case/slash-normalized path: {path}")
        seen.add(key)
        source = Path(row["staged_path"]).resolve(strict=True)
        if source.stat().st_size != row["bytes"] or digest(source) != row["sha256"]:
            raise ValueError(f"Staging changed after scanning: {path}")
        result.append({**row, "path": path, "staged_path": str(source)})
    if not result:
        raise ValueError("Refusing an empty asset bundle")
    return sorted(result, key=lambda row: row["path"].casefold())


class StormWriter:
    def __init__(self, dll: Path, output: Path, count: int):
        if os.name != "nt":
            raise RuntimeError("This build wrapper uses the Windows StormLib DLL")
        self.lib = ctypes.WinDLL(str(dll), use_last_error=True)
        handle, word = ctypes.c_void_p, ctypes.c_uint32
        self.handle = handle()

        def api(name, args):
            fn = getattr(self.lib, name)
            fn.argtypes, fn.restype = args, ctypes.c_bool
            return fn

        class CreateInfo(ctypes.Structure):
            _fields_ = [("size", word), ("version", word), ("user", handle),
                        ("user_size", word), ("stream_flags", word), ("list_flags", word),
                        ("attribute_flags", word), ("signature_flags", word), ("attributes", word),
                        ("sector_size", word), ("raw_chunk_size", word), ("max_files", word)]

        self.create = api("SFileCreateArchive2", [ctypes.c_wchar_p, ctypes.POINTER(CreateInfo), ctypes.POINTER(handle)])
        self.close = api("SFileCloseArchive", [handle])
        self.file_create = api("SFileCreateFile", [handle, ctypes.c_char_p, ctypes.c_uint64, word, word, word, ctypes.POINTER(handle)])
        self.file_write = api("SFileWriteFile", [handle, ctypes.c_void_p, word, word])
        self.file_finish = api("SFileFinishFile", [handle])
        # V1, listfile, no attributes/timestamps, no encryption/single-unit/PTCH.
        # The current Rust reader supports plain or zlib-compressed 4KiB sectors.
        info = CreateInfo()
        info.size, info.version = ctypes.sizeof(CreateInfo), 0
        info.list_flags, info.sector_size, info.max_files = 0x80000200, 4096, count + 2
        self.check(self.create(str(output), ctypes.byref(info), ctypes.byref(self.handle)), "create archive")

    @staticmethod
    def check(ok, operation):
        if not ok:
            raise OSError(ctypes.get_last_error(), operation)

    def add(self, path: str, data: bytes):
        if len(data) >= 2**32:
            raise ValueError(f"File exceeds MPQ V1: {path}")
        file = ctypes.c_void_p()
        flags = 0x80000200 if data else 0x80000000
        self.check(self.file_create(self.handle, path.encode("utf-8"), 0, len(data), 0, flags, ctypes.byref(file)), f"create {path}")
        try:
            if data:
                self.check(self.file_write(file, data, len(data), 0x02), f"write {path}")
        finally:
            self.check(self.file_finish(file), f"finish {path}")

    def finish(self):
        if self.handle:
            handle, self.handle = self.handle, ctypes.c_void_p()
            self.check(self.close(handle), "close archive")


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--scan", required=True, type=Path)
    parser.add_argument("--output", required=True, type=Path)
    parser.add_argument("--stormlib", required=True, type=Path)
    parser.add_argument("--verifier", required=True, type=Path)
    parser.add_argument("--replace", action="store_true", help="Atomically replace an existing generated bundle after verification")
    args = parser.parse_args()
    scan = json.loads(args.scan.read_text(encoding="utf-8-sig"))
    entries = validated_entries(scan)
    output = canonical_path(args.output)
    for source in scan.get("sources", {}).values() if isinstance(scan.get("sources"), dict) else []:
        if isinstance(source, str):
            path = canonical_path(source)
            if output == path or path in output.parents:
                raise ValueError("Output must not overwrite or reside inside a source installation")
    if output.exists() and not args.replace:
        raise FileExistsError(f"{output}; use --replace for a generated bundle")
    dll = args.stormlib.resolve(strict=True)
    verifier = args.verifier.resolve(strict=True)
    lock = json.loads(Path(__file__).with_name("asset_tools.lock.json").read_text(encoding="utf-8"))
    dll_sha = digest(dll)
    if dll_sha != lock["stormlib_dll_sha256"]:
        raise ValueError("StormLib differs from asset_tools.lock.json; audit and pin the build tool first")
    inventory = {"files": [{k: row[k] for k in ("path", "bytes", "sha256")} for row in entries]}
    inventory_bytes = (json.dumps(inventory, ensure_ascii=False, sort_keys=True, separators=(",", ":")) + "\n").encode("utf-8")
    marker = {"format": FORMAT, "schema_version": 1, "external_fallback": False,
              "writer_sha256": dll_sha,
              "coverage": "Conservative reference inventory plus audited exact dependencies; not a minimal reachable closure",
              "files": len(entries), "inventory": INVENTORY,
              "inventory_sha256": hashlib.sha256(inventory_bytes).hexdigest()}
    marker_bytes = (json.dumps(marker, ensure_ascii=False, sort_keys=True, separators=(",", ":")) + "\n").encode("utf-8")
    output.parent.mkdir(parents=True, exist_ok=True)
    temporary = output.with_name(f"{output.name}.building-{os.getpid()}")
    if temporary.exists():
        raise FileExistsError(temporary)
    writer = None
    try:
        writer = StormWriter(dll, temporary, len(entries) + 2)
        for index, row in enumerate(entries, 1):
            data = Path(row["staged_path"]).read_bytes()
            # Verify again at the point of use, not merely in the initial scan.
            if hashlib.sha256(data).hexdigest() != row["sha256"]:
                raise ValueError(f"Staging changed while packing: {row['path']}")
            writer.add(row["path"], data)
            if index % 2000 == 0:
                print(f"packed {index}/{len(entries)}", flush=True)
        writer.add(MARKER, marker_bytes)
        writer.add(INVENTORY, inventory_bytes)
        writer.finish()
        writer = None
        if temporary.stat().st_size >= 2**32:
            raise ValueError("Bundle exceeds V1 bounds; split it into declared packs")
        report = temporary.with_suffix(".verification.json")
        subprocess.run([str(verifier), str(temporary), str(args.scan.resolve()), str(report)], check=True)
        metadata = {"format": FORMAT, "path": output.name, "sha256": digest(temporary),
                    "bytes": temporary.stat().st_size, "files": len(entries), "marker_sha256": hashlib.sha256(marker_bytes).hexdigest(),
                    "writer_sha256": dll_sha, "scan_sha256": digest(args.scan), "verified_by": "wow_assets_tool::asset_verify using the production benilla reader"}
        metadata_file = temporary.with_suffix(".bundle.json")
        metadata_file.write_text(json.dumps(metadata, indent=2) + "\n", encoding="utf-8")
        os.replace(temporary, output)
        try:
            os.replace(report, output.with_suffix(".verification.json"))
            os.replace(metadata_file, output.with_suffix(".bundle.json"))
        except OSError as error:
            raise RuntimeError(f"Verified bundle was published to {output}; sidecar publication failed. Recovery reports: {report}, {metadata_file}") from error
        print(json.dumps(metadata, ensure_ascii=False, indent=2))
    finally:
        if writer:
            writer.finish()
        if temporary.exists():
            temporary.unlink()


if __name__ == "__main__":
    main()
