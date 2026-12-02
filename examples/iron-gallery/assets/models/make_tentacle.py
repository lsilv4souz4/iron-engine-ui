"""Writes tentacle.glb, the gallery's skinned and animated glTF model.

Run from the repository root (standard library only):

    uv run --no-project python examples/iron-gallery/assets/models/make_tentacle.py

A tapered tube standing on a disc. Five joints run up its middle; each
vertex is weighted between the two nearest joints, and the clip "onda"
(LINEAR keyframes, 2 s) bends every joint in turn, so a wave climbs the
tube. Everything is generated here; no third-party asset.
"""
import json
import math
import os
import struct

OUT = os.path.join(os.path.dirname(os.path.abspath(__file__)), "tentacle.glb")
BONES = 5
HEIGHT = 2.0
SEG = BONES * 6          # rings along the tube
AROUND = 24

bin_data = bytearray()
views, accessors = [], []


def align():
    while len(bin_data) % 4:
        bin_data.append(0)


def add(values, fmt, kind, comp, target=None, minmax=False):
    align()
    data = struct.pack("<%d%s" % (len(values), fmt), *values)
    views.append({"buffer": 0, "byteOffset": len(bin_data), "byteLength": len(data)})
    if target:
        views[-1]["target"] = target
    bin_data.extend(data)
    n = {"SCALAR": 1, "VEC2": 2, "VEC3": 3, "VEC4": 4, "MAT4": 16}[kind]
    acc = {"bufferView": len(views) - 1, "componentType": comp,
           "count": len(values) // n, "type": kind}
    if minmax:
        acc["min"] = [min(values[i::n]) for i in range(n)]
        acc["max"] = [max(values[i::n]) for i in range(n)]
    accessors.append(acc)
    return len(accessors) - 1


# Tube.
pos, nrm, uv, joints, weights, idx = [], [], [], [], [], []
step = HEIGHT / BONES
for r in range(SEG + 1):
    y = HEIGHT * r / SEG
    radius = 0.22 * (1 - 0.8 * r / SEG) + 0.02
    # Joint below and blend towards the next one.
    f = min(y / step, BONES - 1e-4)
    j0 = int(f)
    t = f - j0
    j1 = min(j0 + 1, BONES - 1)
    for a in range(AROUND + 1):
        ang = a / AROUND * 2 * math.pi
        s, c = math.sin(ang), math.cos(ang)
        pos += [radius * s, y, radius * c]
        nrm += [s, 0.18, c]
        uv += [a / AROUND, 1 - r / SEG]
        if j1 == j0:
            joints += [j0, 0, 0, 0]
            weights += [1.0, 0.0, 0.0, 0.0]
        else:
            joints += [j0, j1, 0, 0]
            weights += [1 - t, t, 0.0, 0.0]
row = AROUND + 1
for r in range(SEG):
    for a in range(AROUND):
        i = r * row + a
        idx += [i, i + 1, i + row, i + 1, i + row + 1, i + row]
# Normalize normals.
for k in range(0, len(nrm), 3):
    ln = math.sqrt(nrm[k] ** 2 + nrm[k + 1] ** 2 + nrm[k + 2] ** 2)
    nrm[k:k + 3] = [v / ln for v in nrm[k:k + 3]]

tube = {"attributes": {
    "POSITION": add(pos, "f", "VEC3", 5126, 34962, True),
    "NORMAL": add(nrm, "f", "VEC3", 5126, 34962),
    "TEXCOORD_0": add(uv, "f", "VEC2", 5126, 34962),
    "JOINTS_0": add(joints, "H", "VEC4", 5123, 34962),
    "WEIGHTS_0": add(weights, "f", "VEC4", 5126, 34962)},
    "indices": add(idx, "I", "SCALAR", 5125, 34963), "material": 0}

# Base disc.
dpos, dnrm, duv, didx = [0, 0.001, 0], [0, 1, 0], [0.5, 0.5], []
for a in range(AROUND + 1):
    ang = a / AROUND * 2 * math.pi
    dpos += [0.6 * math.sin(ang), 0.001, 0.6 * math.cos(ang)]
    dnrm += [0, 1, 0]
    duv += [0.5 + 0.5 * math.sin(ang), 0.5 + 0.5 * math.cos(ang)]
for a in range(AROUND):
    didx += [0, a + 1, a + 2]
disc = {"attributes": {
    "POSITION": add(dpos, "f", "VEC3", 5126, 34962, True),
    "NORMAL": add(dnrm, "f", "VEC3", 5126, 34962),
    "TEXCOORD_0": add(duv, "f", "VEC2", 5126, 34962)},
    "indices": add(didx, "I", "SCALAR", 5125, 34963), "material": 1}

# Skeleton: node 2 is the first joint, each joint a child of the previous.
ibm = []
for b in range(BONES):
    y = b * step
    ibm += [1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, -y, 0, 1]
ibm_acc = add(ibm, "f", "MAT4", 5126)

# The wave: each joint swings around Z, half a period after the one below.
KEYS = 17
times = [2.0 * k / (KEYS - 1) for k in range(KEYS)]
t_acc = add(times, "f", "SCALAR", 5126, minmax=True)
channels, samplers = [], []
for b in range(BONES):
    rot = []
    for t in times:
        ang = 0.32 * math.sin(2 * math.pi * (t / 2.0) - b * 0.9)
        rot += [0.0, 0.0, math.sin(ang / 2), math.cos(ang / 2)]
    samplers.append({"input": t_acc, "output": add(rot, "f", "VEC4", 5126),
                     "interpolation": "LINEAR"})
    channels.append({"sampler": b, "target": {"node": 2 + b, "path": "rotation"}})

nodes = [
    {"name": "tentáculo", "mesh": 0, "skin": 0},
    {"name": "base", "mesh": 1},
]
for b in range(BONES):
    node = {"name": "junta %d" % b, "translation": [0, 0 if b == 0 else step, 0]}
    if b + 1 < BONES:
        node["children"] = [2 + b + 1]
    nodes.append(node)

gltf = {
    "asset": {"version": "2.0", "generator": "iron-gallery make_tentacle.py"},
    "scene": 0,
    "scenes": [{"nodes": [0, 1, 2]}],
    "nodes": nodes,
    "meshes": [{"name": "tube", "primitives": [tube]}, {"name": "disc", "primitives": [disc]}],
    "materials": [
        {"name": "coral", "pbrMetallicRoughness": {"baseColorFactor": [0.95, 0.38, 0.3, 1],
                                                    "metallicFactor": 0.0, "roughnessFactor": 0.45}},
        {"name": "stone", "pbrMetallicRoughness": {"baseColorFactor": [0.55, 0.57, 0.6, 1],
                                                    "metallicFactor": 0.0, "roughnessFactor": 0.9}},
    ],
    "skins": [{"name": "spine", "joints": list(range(2, 2 + BONES)),
               "inverseBindMatrices": ibm_acc, "skeleton": 2}],
    "animations": [{"name": "onda", "channels": channels, "samplers": samplers}],
    "accessors": accessors,
    "bufferViews": views,
    "buffers": [{"byteLength": 0}],
}
align()
gltf["buffers"][0]["byteLength"] = len(bin_data)
js = json.dumps(gltf, ensure_ascii=False, separators=(",", ":")).encode()
while len(js) % 4:
    js += b" "
total = 12 + 8 + len(js) + 8 + len(bin_data)
with open(OUT, "wb") as f:
    f.write(b"glTF" + struct.pack("<II", 2, total))
    f.write(struct.pack("<I", len(js)) + b"JSON" + js)
    f.write(struct.pack("<I", len(bin_data)) + b"BIN\0" + bytes(bin_data))
print(OUT, total, "bytes")
