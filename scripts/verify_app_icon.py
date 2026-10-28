"""Read the EXE as data and verify its Windows icon resources and shell sizes."""
import argparse
import ctypes as c
import hashlib
import json
from pathlib import Path
import struct


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--exe", type=Path, required=True)
    parser.add_argument("--ico", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    executable_bytes = args.exe.read_bytes()
    pe_offset = struct.unpack_from("<I", executable_bytes, 0x3C)[0]
    assert executable_bytes[pe_offset:pe_offset + 4] == b"PE\0\0"
    subsystem = struct.unpack_from("<H", executable_bytes, pe_offset + 24 + 68)[0]
    assert subsystem == 2, f"Game must use Windows GUI subsystem, got {subsystem}"
    kernel, user, gdi = c.WinDLL("kernel32", use_last_error=True), c.WinDLL("user32", use_last_error=True), c.WinDLL("gdi32", use_last_error=True)
    handle, word = c.c_void_p, c.c_uint32

    def api(lib, name, types, result):
        fn = getattr(lib, name)
        fn.argtypes, fn.restype = types, result
        return fn

    load = api(kernel, "LoadLibraryExW", [c.c_wchar_p, handle, word], handle)
    free = api(kernel, "FreeLibrary", [handle], c.c_bool)
    find = api(kernel, "FindResourceW", [handle, handle, handle], handle)
    size = api(kernel, "SizeofResource", [handle, handle], word)
    resource = api(kernel, "LoadResource", [handle, handle], handle)
    lock = api(kernel, "LockResource", [handle], handle)
    extract = api(user, "PrivateExtractIconsW", [c.c_wchar_p, c.c_int, c.c_int, c.c_int, c.POINTER(handle), c.POINTER(word), word, word], word)
    destroy = api(user, "DestroyIcon", [handle], c.c_bool)
    delete = api(gdi, "DeleteObject", [handle], c.c_bool)

    class IconInfo(c.Structure):
        _fields_ = [("icon", c.c_int), ("x", word), ("y", word), ("mask", handle), ("color", handle)]

    class Bitmap(c.Structure):
        _fields_ = [("type", c.c_int32), ("width", c.c_int32), ("height", c.c_int32), ("row_bytes", c.c_int32), ("planes", c.c_uint16), ("bpp", c.c_uint16), ("bits", handle)]

    info = api(user, "GetIconInfo", [handle, c.POINTER(IconInfo)], c.c_bool)
    bitmap_info = api(gdi, "GetObjectW", [handle, c.c_int, handle], c.c_int)
    ico = args.ico.read_bytes()
    reserved, kind, count = struct.unpack_from("<HHH", ico)
    assert (reserved, kind) == (0, 1)
    frames = {}
    for index in range(count):
        w, h, _, _, _, _, length, offset = struct.unpack_from("<BBBBHHII", ico, 6 + 16 * index)
        frames[(w or 256, h or 256)] = ico[offset:offset + length]
    # LOAD_LIBRARY_AS_DATAFILE: inspect resources without running any application code.
    module = load(str(args.exe.resolve()), None, 0x2)
    if not module:
        raise c.WinError(c.get_last_error())

    def read_resource(name, ty):
        entry = find(module, handle(name), handle(ty))
        assert entry, f"Missing PE resource type={ty}, id={name}"
        return c.string_at(lock(resource(module, entry)), size(module, entry))

    rows = []
    try:
        group = read_resource(1, 14)
        assert struct.unpack_from("<HHH", group) == (0, 1, count)
        for index in range(count):
            w, h, _, _, _, bits, length, rid = struct.unpack_from("<BBBBHHIH", group, 6 + 14 * index)
            dims = (w or 256, h or 256)
            payload = read_resource(rid, 3)
            assert len(payload) == length and payload == frames[dims], dims
            icon, identifier = handle(), word()
            assert extract(str(args.exe.resolve()), 0, dims[0], dims[1], c.byref(icon), c.byref(identifier), 1, 0) == 1 and icon
            details = IconInfo()
            try:
                assert info(icon, c.byref(details)) and details.color
                bitmap = Bitmap()
                assert bitmap_info(details.color, c.sizeof(bitmap), c.byref(bitmap))
                assert (bitmap.width, bitmap.height) == dims, dims
            finally:
                if details.mask:
                    delete(details.mask)
                if details.color:
                    delete(details.color)
                destroy(icon)
            rows.append({"size": dims, "bits": bits, "resource_id": rid, "resource_matches_ico": True, "windows_extraction_ok": True})
    finally:
        free(module)
    report = {"passed": True, "scope": "PE GUI subsystem, group/icon bytes and Windows native icon extraction; application code not executed", "pe_subsystem": subsystem, "exe_sha256": hashlib.sha256(executable_bytes).hexdigest(), "ico_sha256": hashlib.sha256(ico).hexdigest(), "sizes": rows}
    args.output.parent.mkdir(parents=True, exist_ok=True)
    args.output.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
    print(json.dumps(report, indent=2))


if __name__ == "__main__":
    main()
