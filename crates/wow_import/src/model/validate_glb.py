"""Independent GLB readback / CPU skinning contact sheet (requires numpy only).

This checks the written buffer accessors, embedded PNGs, animation samples, and
skin palette without invoking the exporter or a GPU. Native Myth acceptance is
a separate check. Usage: python validate_glb.py cache/original-client
"""
from pathlib import Path
import io
import json
import struct
import sys
import zlib
import numpy as np


def png_read(data):
    assert data[:8] == b"\x89PNG\r\n\x1a\n"
    pos, packed = 8, b""
    while pos < len(data):
        size = struct.unpack_from(">I", data, pos)[0]
        name, payload = data[pos + 4:pos + 8], data[pos + 8:pos + 8 + size]
        if name == b"IHDR":
            width, height, bits, color, _, _, interlace = struct.unpack(">IIBBBBB", payload)
            assert bits == 8 and color == 6 and interlace == 0
        if name == b"IDAT":
            packed += payload
        pos += size + 12
    raw = np.frombuffer(zlib.decompress(packed), dtype=np.uint8).reshape(height, 1 + width * 4)
    rows = np.zeros((height, width * 4), np.uint8)
    for y in range(height):
        filt = int(raw[y, 0])
        for x in range(width * 4):
            a = int(rows[y, x - 4]) if x >= 4 else 0
            b = int(rows[y - 1, x]) if y else 0
            c = int(rows[y - 1, x - 4]) if y and x >= 4 else 0
            if filt == 0:
                predictor = 0
            elif filt == 1:
                predictor = a
            elif filt == 2:
                predictor = b
            elif filt == 3:
                predictor = (a + b) // 2
            else:
                assert filt == 4
                p = a + b - c
                pa, pb, pc = abs(p - a), abs(p - b), abs(p - c)
                predictor = a if pa <= pb and pa <= pc else b if pb <= pc else c
            rows[y, x] = (int(raw[y, x + 1]) + predictor) & 255
    return rows.reshape(height, width, 4)


def png_write(path, image):
    height, width, channels = image.shape
    assert channels == 3
    def chunk(name, payload):
        return struct.pack(">I", len(payload)) + name + payload + struct.pack(">I", zlib.crc32(name + payload))
    raw = b"".join(b"\0" + row.tobytes() for row in image)
    path.write_bytes(b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0)) + chunk(b"IDAT", zlib.compress(raw)) + chunk(b"IEND", b""))


class Model:
    def __init__(self, path):
        raw = path.read_bytes()
        magic, version, length = struct.unpack_from("<4sII", raw)
        assert magic == b"glTF" and version == 2 and length == len(raw)
        size, kind = struct.unpack_from("<I4s", raw, 12)
        assert kind == b"JSON"
        self.doc = json.loads(raw[20:20 + size])
        bin_size, kind = struct.unpack_from("<I4s", raw, 20 + size)
        assert kind == b"BIN\0"
        self.bin = raw[28 + size:28 + size + bin_size]
        self.images = [png_read(self.view(img["bufferView"])) for img in self.doc["images"]]
        self.clips = {a["name"]: a for a in self.doc["animations"]}
        self.skin = self.doc["skins"][0]
        self.inverse = self.access(self.skin["inverseBindMatrices"]).reshape(-1, 4, 4).transpose(0, 2, 1)
        self.primitives = self.doc["meshes"][0]["primitives"]
        for p in self.primitives:
            a = p["attributes"]
            pos, weights, joints, indices = self.access(a["POSITION"]), self.access(a["WEIGHTS_0"]), self.access(a["JOINTS_0"]), self.access(p["indices"])
            assert np.isfinite(pos).all() and indices.max() < len(pos)
            assert joints.max() < len(self.skin["joints"])
            assert np.max(np.abs(weights.sum(axis=1) - 1)) < 1e-5

    def view(self, idx):
        view = self.doc["bufferViews"][idx]
        offset = view.get("byteOffset", 0)
        return self.bin[offset:offset + view["byteLength"]]

    def access(self, idx):
        a = self.doc["accessors"][idx]
        width = {"SCALAR": 1, "VEC2": 2, "VEC3": 3, "VEC4": 4, "MAT4": 16}[a["type"]]
        dtype = {5126: "<f4", 5125: "<u4", 5123: "<u2"}[a["componentType"]]
        return np.frombuffer(self.view(a["bufferView"]), dtype=dtype, count=a["count"] * width, offset=a.get("byteOffset", 0)).reshape(a["count"], width)

    def posed(self, clip, fraction):
        animation = self.clips[clip]
        transforms = {i: {"translation": np.array(n.get("translation", [0, 0, 0]), float), "rotation": np.array([0, 0, 0, 1.]), "scale": np.ones(3)} for i, n in enumerate(self.doc["nodes"])}
        for ch in animation["channels"]:
            sampler = animation["samplers"][ch["sampler"]]
            values = self.access(sampler["output"])
            index = round((len(values) - 1) * fraction)
            transforms[ch["target"]["node"]][ch["target"]["path"]] = values[index]
        local = []
        for node in range(len(self.doc["nodes"])):
            tr = transforms[node]
            x, y, z, w = tr["rotation"]
            r = np.array([[1-2*(y*y+z*z), 2*(x*y-z*w), 2*(x*z+y*w)], [2*(x*y+z*w), 1-2*(x*x+z*z), 2*(y*z-x*w)], [2*(x*z-y*w), 2*(y*z+x*w), 1-2*(x*x+y*y)]])
            matrix = np.eye(4)
            matrix[:3, :3] = r * tr["scale"]
            matrix[:3, 3] = tr["translation"]
            local.append(matrix)
        parents = {child: parent for parent, node in enumerate(self.doc["nodes"]) for child in node.get("children", [])}
        world = {}
        def global_matrix(node):
            if node not in world:
                world[node] = global_matrix(parents[node]) @ local[node] if node in parents else local[node]
            return world[node]
        palette = [global_matrix(node) @ self.inverse[j] for j, node in enumerate(self.skin["joints"])]
        palette = np.array(palette)
        meshes = []
        for p in self.primitives:
            a = p["attributes"]
            pos = self.access(a["POSITION"])
            joints, weights = self.access(a["JOINTS_0"]), self.access(a["WEIGHTS_0"])
            skin = (palette[joints] * weights[:, :, None, None]).sum(axis=1)
            v = np.einsum("nij,nj->ni", skin, np.column_stack([pos, np.ones(len(pos))]))[:, :3]
            normals = np.einsum("nij,nj->ni", skin[:, :3, :3], self.access(a["NORMAL"]))
            meshes.append((p, v, normals))
        return meshes


def render(model, clip, frac, width=400, height=400):
    color = np.full((height, width, 3), [28, 33, 42], np.uint8)
    depth = np.full((height, width), np.inf)
    target = np.array([0., 1., 0.])
    eye = np.array([3.7, 2.7, -5.5])
    front = (target-eye) / np.linalg.norm(target-eye)
    right = np.cross(front, [0., 1., 0.]); right /= np.linalg.norm(right)
    up = np.cross(right, front)
    view = np.array([right, -up, front])
    scale = 105 if "cast" in model.clips else 77
    light = np.array([.2, .8, -.6]); light /= np.linalg.norm(light)
    for p, vertices, normals in model.posed(clip, frac):
        projected = (vertices - target) @ view.T
        projected[:, :2] = projected[:, :2] * scale + np.array([width/2, height/2])
        uv = model.access(p["attributes"]["TEXCOORD_0"])
        material = model.doc["materials"][p["material"]]
        tex_idx = material["pbrMetallicRoughness"]["baseColorTexture"]["index"]
        texture = model.images[model.doc["textures"][tex_idx]["source"]]
        tex_h, tex_w = texture.shape[:2]
        vcolor = model.access(p["attributes"]["COLOR_0"]) if "COLOR_0" in p["attributes"] else np.ones((len(vertices), 4))
        for triangle in model.access(p["indices"]).reshape(-1, 3):
            a, b, c = projected[triangle]
            lo = np.maximum(np.floor(np.minimum(np.minimum(a[:2], b[:2]), c[:2])).astype(int), [0, 0])
            hi = np.minimum(np.ceil(np.maximum(np.maximum(a[:2], b[:2]), c[:2])).astype(int), [width-1, height-1])
            if np.any(lo > hi):
                continue
            xx, yy = np.meshgrid(np.arange(lo[0], hi[0]+1), np.arange(lo[1], hi[1]+1))
            den = (b[1]-c[1])*(a[0]-c[0])+(c[0]-b[0])*(a[1]-c[1])
            if abs(den) < 1e-8:
                continue
            wa = ((b[1]-c[1])*(xx-c[0])+(c[0]-b[0])*(yy-c[1])) / den
            wb = ((c[1]-a[1])*(xx-c[0])+(a[0]-c[0])*(yy-c[1])) / den
            wc = 1-wa-wb
            bary = np.stack([wa, wb, wc], axis=-1)
            zz = bary @ projected[triangle, 2]
            mask = (bary.min(axis=-1) >= 0) & (zz < depth[yy, xx])
            st = bary @ uv[triangle]
            texels = texture[(st[..., 1] * tex_h).astype(int) % tex_h, (st[..., 0] * tex_w).astype(int) % tex_w] / 255
            rgba = texels * (bary @ vcolor[triangle])
            if material["alphaMode"] == "MASK":
                mask &= rgba[..., 3] >= material.get("alphaCutoff", .5)
            n = bary @ normals[triangle]
            n /= np.maximum(np.linalg.norm(n, axis=-1, keepdims=True), 1e-8)
            shade = .5 + .5 * np.maximum(n @ light, 0)
            rgb = np.clip(rgba[..., :3] * shade[..., None] * 255, 0, 255).astype(np.uint8)
            color[yy[mask], xx[mask]] = rgb[mask]
            depth[yy[mask], xx[mask]] = zz[mask]
    return color


def main():
    folder = Path(sys.argv[1]) if len(sys.argv) > 1 else Path("cache/original-client")
    mage, wolf = Model(folder / "mage.glb"), Model(folder / "monster.glb")
    jobs = [(mage, "idle", 0), (mage, "walk", .5), (mage, "cast", .5), (mage, "death", .85), (wolf, "idle", 0), (wolf, "walk", .5), (wolf, "attack", .5), (wolf, "death", .85)]
    images = [render(*job) for job in jobs]
    contact = np.concatenate([np.concatenate(images[:4], axis=1), np.concatenate(images[4:], axis=1)], axis=0)
    output = folder / "models-cpu-preview.png"
    png_write(output, contact)
    print(json.dumps({"glb_accessor_readback": "passed", "skin_weight_readback": "passed", "embedded_png_decode": "passed", "cpu_pose_preview": str(output), "rows": ["mage idle/walk/cast/death", "wolf idle/walk/attack/death"]}))


if __name__ == "__main__":
    main()
