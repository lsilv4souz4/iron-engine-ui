"""Writes desk.glb, the original glTF model of the gallery's 3D page.

Run from the repository root (needs only the standard library):

    uv run --no-project python examples/iron-gallery/assets/models/make_desk.py

A tiled floor (scene3d-tiles.jpg, repeated), a table (top and four legs in
one node tree), a lamp (stand, arm and an emissive shade, with a point
light in KHR_lights_punctual) and a lathed vase. Everything is generated
here; no third-party asset.
"""
import json
import math
import os
import struct

HERE = os.path.dirname(os.path.abspath(__file__))
TILES = os.path.join(HERE, "..", "images", "scene3d-tiles.jpg")
OUT = os.path.join(HERE, "desk.glb")

bin_data = bytearray()
views = []
accessors = []


def align():
    while len(bin_data) % 4:
        bin_data.append(0)


def add_view(data, target=None):
    align()
    views.append({"buffer": 0, "byteOffset": len(bin_data), "byteLength": len(data)})
    if target:
        views[-1]["target"] = target
    bin_data.extend(data)
    return len(views) - 1


def add_accessor(values, kind, comp=5126, minmax=False):
    n = {"SCALAR": 1, "VEC2": 2, "VEC3": 3}[kind]
    fmt = {5126: "f", 5125: "I"}[comp]
    data = struct.pack("<%d%s" % (len(values), fmt), *values)
    view = add_view(data, 34963 if comp == 5125 else 34962)
    acc = {"bufferView": view, "componentType": comp, "count": len(values) // n, "type": kind}
    if minmax:
        acc["min"] = [min(values[i::n]) for i in range(n)]
        acc["max"] = [max(values[i::n]) for i in range(n)]
    accessors.append(acc)
    return len(accessors) - 1


meshes = []


def add_mesh(name, pos, nrm, uv, idx, material):
    p = add_accessor(pos, "VEC3", minmax=True)
    n = add_accessor(nrm, "VEC3")
    t = add_accessor(uv, "VEC2")
    i = add_accessor(idx, "SCALAR", 5125)
    meshes.append({"name": name, "primitives": [{
        "attributes": {"POSITION": p, "NORMAL": n, "TEXCOORD_0": t},
        "indices": i, "material": material}]})
    return len(meshes) - 1


def box(sx, sy, sz, uv_scale=1.0):
    faces = [((1, 0, 0), (0, 0, -1), (0, 1, 0)), ((-1, 0, 0), (0, 0, 1), (0, 1, 0)),
             ((0, 1, 0), (1, 0, 0), (0, 0, -1)), ((0, -1, 0), (1, 0, 0), (0, 0, 1)),
             ((0, 0, 1), (1, 0, 0), (0, 1, 0)), ((0, 0, -1), (-1, 0, 0), (0, 1, 0))]
    h = (sx / 2, sy / 2, sz / 2)
    pos, nrm, uv, idx = [], [], [], []
    for n, u, v in faces:
        base = len(pos) // 3
        for su, sv in [(-1, -1), (1, -1), (1, 1), (-1, 1)]:
            pos += [(n[k] + u[k] * su + v[k] * sv) * h[k] for k in range(3)]
            nrm += list(n)
            uv += [(su + 1) / 2 * uv_scale, (1 - sv) / 2 * uv_scale]
        idx += [base, base + 1, base + 2, base, base + 2, base + 3]
    return pos, nrm, uv, idx


def lathe(profile, segments=40):
    """Surface of revolution around +Y of (radius, height) points."""
    pos, nrm, uv, idx = [], [], [], []
    rows = len(profile)
    for r_i, (r, y) in enumerate(profile):
        # Profile normal from neighbouring points (outward).
        a = profile[max(r_i - 1, 0)]
        b = profile[min(r_i + 1, rows - 1)]
        dr, dy = b[0] - a[0], b[1] - a[1]
        ln = math.hypot(dr, dy) or 1.0
        nr, ny = dy / ln, -dr / ln
        for s in range(segments + 1):
            ang = s / segments * 2 * math.pi
            c, si = math.cos(ang), math.sin(ang)
            pos += [r * si, y, r * c]
            nrm += [nr * si, ny, nr * c]
            uv += [s / segments, 1 - r_i / (rows - 1)]
    row = segments + 1
    for r_i in range(rows - 1):
        for s in range(segments):
            a = r_i * row + s
            b = a + row
            idx += [a, a + 1, b, a + 1, b + 1, b]
    return pos, nrm, uv, idx


def cylinder(radius, height, segments=32):
    # The rim points repeat (a hair apart) so the caps get their own normals.
    return lathe([(0.0, 0.0), (radius, 0.0), (radius, 0.0001), (radius, height - 0.0001),
                  (radius, height), (0.0, height)], segments)


# Images, samplers, textures, materials.
with open(TILES, "rb") as f:
    jpeg = f.read()
tiles_view = add_view(jpeg)
images = [{"bufferView": tiles_view, "mimeType": "image/jpeg", "name": "tiles"}]
samplers = [{"wrapS": 10497, "wrapT": 10497, "magFilter": 9729, "minFilter": 9987}]
textures = [{"source": 0, "sampler": 0}]
materials = [
    {"name": "tiles", "pbrMetallicRoughness": {"baseColorTexture": {"index": 0},
                                               "metallicFactor": 0.0, "roughnessFactor": 0.85}},
    {"name": "wood", "pbrMetallicRoughness": {"baseColorFactor": [0.42, 0.24, 0.12, 1],
                                              "metallicFactor": 0.0, "roughnessFactor": 0.6}},
    {"name": "steel", "pbrMetallicRoughness": {"baseColorFactor": [0.8, 0.8, 0.82, 1],
                                               "metallicFactor": 1.0, "roughnessFactor": 0.35}},
    {"name": "shade", "pbrMetallicRoughness": {"baseColorFactor": [1.0, 0.95, 0.8, 1],
                                               "metallicFactor": 0.0, "roughnessFactor": 0.9},
     "emissiveFactor": [1.0, 0.85, 0.55], "doubleSided": True},
    {"name": "glaze", "pbrMetallicRoughness": {"baseColorFactor": [0.05, 0.35, 0.45, 1],
                                               "metallicFactor": 0.0, "roughnessFactor": 0.15}},
]

# Meshes.
fl = 3.0
floor = add_mesh("floor",
                 [-fl, 0, -fl, fl, 0, -fl, fl, 0, fl, -fl, 0, fl], [0, 1, 0] * 4,
                 [0, 0, 3, 0, 3, 3, 0, 3], [0, 3, 2, 0, 2, 1], 0)
top = add_mesh("table top", *box(1.6, 0.06, 0.9), 1)
leg = add_mesh("table leg", *box(0.06, 0.72, 0.06), 1)
stand = add_mesh("lamp stand", *cylinder(0.11, 0.03), 2)
arm = add_mesh("lamp arm", *cylinder(0.012, 0.45), 2)
shade = add_mesh("lamp shade", *lathe([(0.03, 0.0), (0.06, -0.01), (0.13, -0.14)], 40), 3)
vase = add_mesh("vase", *lathe([(0.0, 0.0), (0.07, 0.0), (0.1, 0.06), (0.11, 0.14), (0.07, 0.24),
                                (0.045, 0.3), (0.055, 0.34), (0.05, 0.345)], 48), 4)

# Nodes.
nodes = [
    {"name": "floor", "mesh": floor},                                              # 0
    {"name": "table", "translation": [0, 0, 0], "children": [2, 3, 4, 5, 6, 7, 10]},  # 1
    {"name": "top", "mesh": top, "translation": [0, 0.75, 0]},                    # 2
]
for x, z in [(-0.72, -0.37), (0.72, -0.37), (-0.72, 0.37), (0.72, 0.37)]:
    nodes.append({"name": "leg", "mesh": leg, "translation": [x, 0.36, z]})      # 3..6
nodes.append({"name": "lamp", "translation": [0.5, 0.78, -0.15], "children": [8]})  # 7
nodes.append({"name": "lamp stand", "mesh": stand, "children": [9]})          # 8
nodes.append({"name": "lamp arm", "mesh": arm,
              "rotation": [0, 0, math.sin(-0.25), math.cos(-0.25)],
              "children": [11]})                                             # 9
nodes.append({"name": "vase", "mesh": vase, "translation": [-0.4, 0.78, 0.05]})  # 10
nodes.append({"name": "lamp head", "translation": [0, 0.45, 0],
              "rotation": [0, 0, math.sin(0.6), math.cos(0.6)],
              "children": [12, 13]})                                         # 11
nodes.append({"name": "lamp shade", "mesh": shade})                           # 12
nodes.append({"name": "lamp bulb", "translation": [0, -0.08, 0],
              "extensions": {"KHR_lights_punctual": {"light": 0}}})          # 13

gltf = {
    "asset": {"version": "2.0", "generator": "iron-gallery make_desk.py"},
    "extensionsUsed": ["KHR_lights_punctual"],
    "extensions": {"KHR_lights_punctual": {"lights": [
        {"type": "point", "color": [1.0, 0.8, 0.55], "intensity": 1.6, "range": 6.0}]}},
    "scene": 0,
    "scenes": [{"name": "desk", "nodes": [0, 1]}],
    "nodes": nodes,
    "meshes": meshes,
    "materials": materials,
    "textures": textures,
    "samplers": samplers,
    "images": images,
    "accessors": accessors,
    "bufferViews": views,
    "buffers": [{"byteLength": 0}],
}
align()
gltf["buffers"][0]["byteLength"] = len(bin_data)
js = json.dumps(gltf, separators=(",", ":")).encode()
while len(js) % 4:
    js += b" "
total = 12 + 8 + len(js) + 8 + len(bin_data)
with open(OUT, "wb") as f:
    f.write(b"glTF" + struct.pack("<II", 2, total))
    f.write(struct.pack("<I", len(js)) + b"JSON" + js)
    f.write(struct.pack("<I", len(bin_data)) + b"BIN\0" + bytes(bin_data))
print(OUT, total, "bytes")
