"""Build the Movara Xinjiekou demonstration scene with Blender 5.3.

Run from the repository root with movara-server running. See docs/zh/workbench.md.
All meshes are in metres, north +Y. Sources of dimensions and deviations from
the physical site are documented alongside the example.
"""

import argparse
import json
import math
from pathlib import Path
import random
import struct
import sys
from urllib.request import Request, urlopen

import bpy
from mathutils import Vector

ROOT = Path(__file__).resolve().parents[1]
CACHE = ROOT / ".cache/xinjiekou"
CACHE.mkdir(parents=True, exist_ok=True)
sys.path.append(str(CACHE / "lib"))
import shapely as sh
from PIL import Image, ImageDraw, ImageFont

OPT = argparse.ArgumentParser()
OPT.add_argument("--view", type=Path, help="Compiled NetworkView JSON, in metres")
OPT.add_argument("--server", default="http://127.0.0.1:8765")
OPT.add_argument("--font", default="/usr/share/fonts/truetype/wqy/wqy-zenhei.ttc")
ARGS = OPT.parse_args(sys.argv[sys.argv.index("--") + 1 :] if "--" in sys.argv else [])
OUT = ROOT / "assets/scenes/XinjiekouSquare.glb"
OUT.parent.mkdir(exist_ok=True)
rng = random.Random(1912)
pi = math.pi
cos, sin = math.cos, math.sin


def network():
    if ARGS.view:
        return json.loads(ARGS.view.read_bytes())
    url = ARGS.server + "/api/projects"
    source = (ROOT / "assets/maps/XinjiekouSquare.movara.json").read_bytes()
    req = Request(
        url, b'{"project":' + source + b"}", {"Content-Type": "application/json"}
    )
    with urlopen(req) as response:
        url += "/" + json.load(response)["project_id"]
    try:
        with urlopen(url + "/network-view") as response:
            return json.load(response)
    finally:
        urlopen(Request(url, method="DELETE")).close()


def xy(p):
    return p["x"], p["y"]


def exclusions(view):
    occupied, corridors = [], []
    for surface in view["road_surfaces"]:
        inside, outside = [
            [xy(p) for p in surface[k]] for k in ("inner_boundary", "outer_boundary")
        ]
        occupied.append(sh.Polygon(inside + outside[::-1]).buffer(0))
        for i, j in ((0, 1), (-1, -2)):
            x, y = outside[i]
            if max(abs(x), abs(y)) < 244:
                continue
            a = math.atan2(y - outside[j][1], x - outside[j][0])
            dx, dy = 300 * cos(a), 300 * sin(a)
            corridors.append(
                sh.Polygon(
                    [
                        inside[i],
                        (x, y),
                        (x + dx, y + dy),
                        (inside[i][0] + dx, inside[i][1] + dy),
                    ]
                ).buffer(3)
            )
    for group in view.get("junction_corners", {}).values():
        occupied.append(
            sh.Polygon([xy(p) for c in group for p in c["shoulder"]]).buffer(0)
        )
    for path, width in zip(view["sidewalks"], view["sidewalk_widths"], strict=True):
        occupied.append(sh.LineString(list(map(xy, path))).buffer(width / 2))
    for cross in view["crosswalks"]:
        x, y = xy(cross["center"])
        occupied.append(
            sh.Point(x, y).buffer(math.hypot(cross["length"], cross["width"]) / 2)
        )
    for s in view["signals"]:
        occupied.append(sh.Point(xy(s["position"])).buffer(3))
    for rail in view["guardrails"]:
        occupied.append(sh.LineString(list(map(xy, rail["points"]))).buffer(0.35))
    return sh.union_all(occupied, grid_size=0.001), sh.union_all(
        corridors, grid_size=0.001
    )


roads, clear = exclusions(network())
blocked = roads.union(clear)
sh.prepare(blocked)
bpy.ops.wm.read_factory_settings(use_empty=True)


def material(name, rgb, rough=0.52, metal=0.05, emit=0):
    m = bpy.data.materials.new(name)
    m.use_nodes = True
    shader = m.node_tree.nodes.get("Principled BSDF")
    color = tuple((v / 255) ** 2.2 for v in bytes.fromhex(rgb)) + (1.0,)
    shader.inputs["Base Color"].default_value = color
    shader.inputs["Metallic"].default_value = metal
    shader.inputs["Roughness"].default_value = rough
    if emit:
        shader.inputs["Emission Color"].default_value = color
        shader.inputs["Emission Strength"].default_value = emit
    return m


def map_texture(m, img, channel):
    path = CACHE / (m.name + channel + ".png")
    img.save(path)
    node = m.node_tree.nodes.new("ShaderNodeTexImage")
    node.image = bpy.data.images.load(str(path))
    bsdf = m.node_tree.nodes["Principled BSDF"]
    m.node_tree.links.new(node.outputs["Color"], bsdf.inputs[channel])


def curtain(name, frame, tint, band):
    m = material("Windows " + name, "ffffff", 0.23, 0.32, 0.84)
    img = Image.new("RGB", (512, 512), "#" + frame)
    night = Image.new("RGB", img.size)
    d, glow = ImageDraw.Draw(img), ImageDraw.Draw(night)
    for y in range(0, 512, 64):
        for x in range(0, 512, 32):
            shade = rng.uniform(0.8, 1.13)
            glass = tuple(int(c * shade) for c in bytes.fromhex(tint))
            pane = (x + 1, y + band, x + 30, y + 60)
            d.rectangle(pane, fill=glass)
            d.line((x + 1, y + band, x + 30, y + band), fill="#bccbd0")
            d.line((x + 2, y + band + 2, x + 2, y + 59), fill="#405160")
            d.line((x, y + 61, x + 31, y + 61), fill="#34424b")
            if rng.random() < 0.28:
                c = rng.choice(["#ffd59d", "#d5b18a", "#fff2d5", "#a9bbca"])
                glow.rectangle(pane, fill=c)
                glow.rectangle(
                    (x + 1, y + band, x + 30, y + band + rng.randint(1, 22)),
                    fill="#72634f",
                )
                glow.line((x + 15, y + band, x + 15, y + 60), fill="#312f30", width=2)
                glow.rectangle((x + 6, y + 52, x + 16, y + 60), fill="#574c40")
    map_texture(m, img, "Base Color")
    map_texture(m, night, "Emission Color")
    return m


silver = material("Aluminium", "c9ced0", 0.29, 0.48)
cream = material("Limestone", "ddd0bb")
white = material("Porcelain", "f3f2ed")
charcoal = material("Basalt", "343c47")
gold = material("Brass", "d3a167", 0.28, 0.66)
strip = material("Windows Lightline", "ffcf8a", 0.32, 0.05, 1.25)
lit = material("Windows Canopy", "ffebc1", 0.3, 0.1, 1.2)
jade = curtain("Jinling", "ecebe7", "31726d", 18)
sky = curtain("Sky", "8195a3", "6591ae", 6)
steel = curtain("Steel", "5a6a77", "465f74", 11)
aqua = curtain("Crystal", "a7bac2", "83a5b5", 3)
shops = curtain("Arcade", "928978", "505563", 8)
dark = material("Polished granite", "443532", 0.24, 0.23)
bronze = material("Bronze", "69513a", 0.42, 0.55)
patina = material("Patina", "453f31", 0.54, 0.4)
lawn = material("Clipped hedge", "48632b")
roof = material("Roof", "797e80")
plaza = material("Paving", "c5bfb6", 0.83)
tiles = Image.new("RGB", (256, 256), "#888788")
td = ImageDraw.Draw(tiles)
for y in range(0, 256, 32):
    for x in range(-32, 256, 64):
        x += 32 * ((y // 32) % 2)
        v = rng.randint(178, 201)
        td.rectangle((x, y, x + 62, y + 30), fill=(v, v - 3, v - 8))
map_texture(plaza, tiles, "Base Color")


class Batch:
    """One indexed mesh per architectural assembly, with metre-based facade UVs."""

    def __init__(self, name):
        self.name = name
        self.points = []
        self.faces = []
        self.tex = []
        self.mats = []
        self.ids = []

    def face(self, points, m, uv=None):
        i = len(self.points)
        self.points.extend(points)
        self.faces.append(tuple(range(i, i + len(points))))
        if m not in self.mats:
            self.mats.append(m)
        self.ids.append(self.mats.index(m))
        self.tex.extend(uv if uv else [(x / 6, y / 6) for x, y, z in points])

    def slab(self, path, z, top, m, tile=(29, 25)):
        a = [(x, y, z) for x, y in path]
        b = [(x, y, top) for x, y in path]
        self.face(b, m)
        self.face(a[::-1], m)
        for i in range(len(a)):
            u = math.dist(a[i - 1], a[i]) / tile[0]
            v = (top - z) / tile[1]
            self.face(
                [a[i - 1], a[i], b[i], b[i - 1]], m, [(0, 0), (u, 0), (u, v), (0, v)]
            )

    def box(self, x, y, z, w, d, h, m, cut=0, roundness=1):
        self.slab(rect(x, y, w, d, cut, roundness), z, z + h, m)

    def rod(self, a, b, r, m, tip=None, n=8):
        axis = Vector(b) - Vector(a)
        u = axis.orthogonal().normalized()
        v = axis.normalized().cross(u)

        def rim(p, t):
            return [
                tuple(
                    Vector(p) + t * (u * cos(i * 2 * pi / n) + v * sin(i * 2 * pi / n))
                )
                for i in range(n)
            ]

        lo, hi = rim(a, r), rim(b, r if tip is None else tip)
        self.face(hi, m)
        self.face(lo[::-1], m)
        for i in range(n):
            self.face([lo[i - 1], lo[i], hi[i], hi[i - 1]], m)

    def orb(self, x, y, z, a, b, c, m, n=10, jitter=0):
        for j in range(n // 2 + 1):
            lat = j * 2 * pi / n - pi / 2
            ring = []
            for i in range(n):
                theta = i * 2 * pi / n + j * 0.23
                r = cos(lat) * (1 + rng.uniform(-jitter, jitter))
                ring.append(
                    (x + a * r * cos(theta), y + b * r * sin(theta), z + c * sin(lat))
                )
            if j:
                for i in range(n):
                    q = [prev[i - 1], prev[i], ring[i], ring[i - 1]]
                    self.face(q[1:] if j == 1 else q[:3] if j == n // 2 else q, m)
            prev = ring

    def mesh(self):
        data = bpy.data.meshes.new(self.name)
        data.from_pydata(self.points, [], self.faces)
        for m in self.mats:
            data.materials.append(m)
        data.polygons.foreach_set("material_index", self.ids)
        if any(m.node_tree.nodes.get("Image Texture") for m in self.mats):
            data.uv_layers.new().data.foreach_set(
                "uv", [v for pair in self.tex for v in pair]
            )
        data.update()
        return data


def rect(x, y, w, d, c=0, n=1):
    corners = []
    for i, (a, b) in enumerate([(1, 1), (-1, 1), (-1, -1), (1, -1)]):
        for k in range(n + 1 if c else 1):
            t = (i + k / n) * pi / 2
            corners.append(
                (x + a * (w / 2 - c) + c * cos(t), y + b * (d / 2 - c) + c * sin(t))
            )
    return corners


def place(data, x=0, y=0, angle=0, scale=1):
    obj = bpy.data.objects.new(data.name, data)
    bpy.context.collection.objects.link(obj)
    obj.location = (x, y, 0)
    obj.rotation_euler.z = angle
    obj.scale = (scale,) * 3 if isinstance(scale, (int, float)) else scale
    return obj


def paving():
    ground = Batch("Subgrade")
    # The renderer puts grass at -6 cm. Leave one centimetre of depth separation.
    ground.face([(x, y, -0.05) for x, y in rect(0, 0, 1080, 1080)], roof)
    place(ground.mesh())
    stone = Batch("Plaza")
    for x in (-1, 1):
        for y in (-1, 1):
            parcel = sh.box(
                min(0, x * 246), min(0, y * 246), max(0, x * 246), max(0, y * 246)
            )
            polygon = (
                parcel.difference(sh.Point(0, 0).buffer(18))
                .difference(blocked.buffer(0.04, quad_segs=2))
                .simplify(0.015)
            )
            for tri in sh.constrained_delaunay_triangles(polygon).geoms:
                stone.face(
                    [
                        (a, b, 0.11)
                        for a, b in list(sh.orient_polygons(tri).exterior.coords)[:3]
                    ],
                    plaza,
                )
    place(stone.mesh())


paving()


def sign(batch, text, x, y, z, w, h, angle=0, fg="#ffebb9", bg="#31393f"):
    img = Image.new("RGB", (768, 144), bg)
    d = ImageDraw.Draw(img)
    font = ImageFont.truetype(ARGS.font, 102)
    d.text((384, 67), text, fill=fg, font=font, anchor="mm")
    m = material("Windows " + text, "ffffff", 0.45, 0.05, 0.85)
    map_texture(m, img, "Base Color")
    map_texture(m, img, "Emission Color")
    points = [
        (x + dx * w * cos(angle), y + dx * w * sin(angle), z + dz * h)
        for dx, dz in [(-0.5, 0), (0.5, 0), (0.5, 1), (-0.5, 1)]
    ]
    batch.face(points, m, [(0, 0), (1, 0), (1, 1), (0, 1)])


def monument():
    b = Batch("Sun Yat-sen • 1912")
    for r, z, t, m in [
        (17.35, 0, 0.18, cream),
        (16.98, 0.18, 0.31, white),
        (16.58, 0.31, 0.44, cream),
        (16.2, 0.44, 0.52, lawn),
        (11.6, 0.52, 0.63, white),
        (11.4, 0.63, 0.68, lawn),
        (6.3, 0.68, 0.74, cream),
        (5.7, 0.74, 0.84, white),
        (5.1, 0.84, 0.94, cream),
    ]:
        b.rod((0, 0, z), (0, 0, t), r, m, n=96)
    petals = [material("Scarlet", "b32134"), material("Saffron", "ffa826")]
    # Repeated wedges of individual flowers and clipped hedges.
    blossom = Batch("Parterre")
    foliage = material("Boxwood", "304a28")
    accents = [material("Rose", "ec5f53"), material("Marigold", "ffd773")]
    for row, (r, width, h, n) in enumerate(
        [(14.7, 1.12, 0.64, 21), (13.3, 1.22, 0.62, 20), (7.4, 0.8, 0.84, 12)]
    ):
        for i in range(n):
            for j in range(6):
                theta = 0.014 + (i + rng.uniform(0.15, 0.85)) * (pi / 12 - 0.028) / n
                radius = r + width * ((j + rng.random()) / 6 - 0.5)
                blossom.orb(
                    radius * cos(theta),
                    radius * sin(theta),
                    h + rng.uniform(0, 0.076),
                    0.122,
                    0.125,
                    0.12,
                    rng.choice(
                        [accents[row % 2], petals[row % 2], petals[row % 2], lawn]
                    ),
                    4,
                )
    for i in range(5):
        angle = (i + 0.5) * pi / 60
        blossom.orb(
            9.5 * cos(angle),
            9.5 * sin(angle),
            0.86,
            0.97,
            0.66,
            0.55,
            foliage,
            10,
            0.09,
        )
    flowers = blossom.mesh()
    for i in range(24):
        a = i * pi / 12
        place(flowers, angle=a)
        for r, w, h, m in [
            (14.7, 1.16, 0.64, petals[0]),
            (13.3, 1.32, 0.62, petals[1]),
            (9.5, 2.05, 0.85, lawn),
            (7.4, 0.85, 0.84, petals[0]),
        ]:
            steps = [a + 0.014 + t * (pi / 12 - 0.028) / 6 for t in range(7)]
            path = [((r + w / 2) * cos(t), (r + w / 2) * sin(t)) for t in steps]
            path += [((r - w / 2) * cos(t), (r - w / 2) * sin(t)) for t in steps[::-1]]
            b.slab(path, 0.5, h, m)
        if i % 2 == 0:
            x, y = 15.94 * cos(a), 15.94 * sin(a)
            b.rod((x, y, 0.45), (x, y, 1.12), 0.12, charcoal)
            b.rod((x, y, 1.12), (x, y, 1.37), 0.12, lit)
            b.rod((x, y, 1.37), (x, y, 1.42), 0.15, dark)
    for z, w, h, m in [
        (0.94, 4.6, 0.25, dark),
        (1.19, 4.12, 0.24, dark),
        (1.43, 3.48, 0.17, bronze),
        (1.6, 3.22, 0.23, dark),
        (1.83, 2.95, 2.93, dark),
        (4.76, 3.15, 0.12, gold),
        (4.88, 3.4, 0.21, dark),
        (5.09, 3.02, 0.17, dark),
        (5.26, 2.82, 0.11, patina),
    ]:
        b.box(0, 0, z, w, w, h, m, 0.06)
    sign(b, "孙中山先生", 0, -1.48, 3.42, 2.55, 0.64, bg="#402d29")
    sign(b, "1866 – 1925", 0, -1.48, 2.82, 1.82, 0.38, bg="#402d29")

    # Figure faces south. Advancing left foot, right hand on the walking stick.
    def limb(a, c, r, t):
        b.rod(a, c, r, bronze, t, 14)

    for side in [-1, 1]:
        x = side * 0.36
        y = -side * 0.39
        b.orb(x, y - 0.13, 5.53, 0.245, 0.48, 0.16, patina, 14)
        limb((x, y, 5.57), (x, y * 0.63, 6.97), 0.23, 0.27)
        limb((x, y * 0.63, 6.97), (x, 0, 8.12), 0.27, 0.35)
        b.orb(x, y * 0.63, 6.97, 0.27, 0.27, 0.29, bronze)
    # Tailored coat, flared hem, overlapping lapels and collar.
    rings = []
    for z, rx, ry, shift in [
        (6.91, 0.83, 0.66, 0.13),
        (7.35, 0.76, 0.61, 0.09),
        (8.12, 0.64, 0.49, 0),
        (8.85, 0.66, 0.46, -0.02),
        (9.8, 0.82, 0.5, -0.04),
        (10.02, 0.53, 0.34, -0.05),
    ]:
        ring = []
        for i in range(32):
            a = i * pi / 16
            fold = 1 + 0.043 * cos(8 * a) * max(0, 9 - z)
            ring.append((rx * cos(a) * fold, shift + ry * sin(a) * fold, z))
        if rings:
            for i in range(32):
                b.face([rings[-1][i - 1], rings[-1][i], ring[i], ring[i - 1]], bronze)
        rings.append(ring)
    b.face(rings[0][::-1], patina)
    b.face(rings[-1], bronze)
    for side in [-1, 1]:

        def lapel(x, y, z):
            return (side * x, y, z)

        b.face(
            [
                lapel(0.05, -0.545, 8.76),
                lapel(0.52, -0.49, 9.56),
                lapel(0.34, -0.51, 9.6),
                lapel(0.48, -0.48, 9.71),
                lapel(0.24, -0.36, 10.06),
            ],
            patina,
        )
        b.rod(
            (side * 0.22, -0.53, 9.96), (side * 0.07, -0.56, 8.94), 0.038, bronze, 0.012
        )
    b.rod((0, -0.54, 9.9), (0, -0.57, 9.26), 0.072, patina, 0.085)
    for i in range(5):
        b.orb(0.06, -0.51 - i * 0.004, 8.8 - i * 0.31, 0.052, 0.06, 0.05, gold, 6)
    for s, elbow, wrist in [
        (-1, (-1.02, -0.14, 8.8), (-0.98, -0.95, 8.45)),
        (1, (1, 0.1, 8.8), (0.91, -0.21, 7.95)),
    ]:
        shoulder = (s * 0.73, 0, 9.61)
        b.orb(*shoulder, 0.32, 0.36, 0.35, bronze, 12)
        limb(shoulder, elbow, 0.315, 0.23)
        b.orb(*elbow, 0.245, 0.25, 0.24, bronze)
        limb(elbow, wrist, 0.24, 0.18)
        b.orb(*wrist, 0.171, 0.215, 0.19, bronze, 12)
    b.rod((-1.07, -1, 5.37), (-0.98, -0.95, 8.48), 0.047, patina, 0.066)
    b.orb(-0.98, -0.95, 8.48, 0.125, 0.18, 0.1, gold)
    limb((0, -0.06, 9.86), (0, -0.1, 10.4), 0.23, 0.23)
    b.orb(0, -0.1, 10.62, 0.379, 0.408, 0.48, bronze, 20)
    b.orb(0, -0.225, 10.43, 0.302, 0.314, 0.31, bronze, 16)
    b.orb(0, -0.047, 10.873, 0.352, 0.38, 0.247, patina, 16)
    for s in [-1, 1]:
        b.orb(s * 0.37, -0.12, 10.54, 0.066, 0.089, 0.131, bronze)
        b.orb(s * 0.147, -0.47, 10.611, 0.121, 0.057, 0.047, patina)
        b.orb(s * 0.148, -0.468, 10.68, 0.145, 0.06, 0.049, bronze)
        b.orb(s * 0.086, -0.534, 10.405, 0.099, 0.04, 0.044, patina)
    b.rod((0, -0.574, 10.478), (0, -0.473, 10.7), 0.085, bronze, 0.039)
    b.orb(0, -0.465, 10.257, 0.13, 0.06, 0.097, bronze)
    place(b.mesh())


monument()


def tower(name, x, y, w, d, base, top, m, cut=3, steps=1):
    b = Batch(name)
    crown = top - 6
    b.box(x, y, base, w, d, crown - base, m, cut, steps)
    for j in range(1, int((crown - base) / 12)):
        b.box(x, y, base + j * 12, w + 0.36, d + 0.36, 0.26, silver, cut, steps)
    for sign_x in (-1, 1):
        for side in (-1, 1):
            b.box(
                x + sign_x * (w / 2 - cut - 0.35),
                y + side * d / 2,
                base,
                0.66,
                0.76,
                crown - base,
                silver,
            )
    for i in range(3):
        b.box(x, y, crown + i * 2, w - 2.5 * i, d - 2.5 * i, 1.68, m, cut)
        b.box(
            x,
            y,
            crown + i * 2 + 1.68,
            w - 2.5 * i + 0.3,
            d - 2.5 * i + 0.3,
            0.32,
            strip,
            cut,
        )
    b.box(x, y, top - 0.21, w - 6, d - 6, 0.24, roof, cut)
    place(b.mesh())


def mall(name, x, y, h, m, trim, corner):
    b = Batch(name)
    w = 91
    a, bDir = math.copysign(1, x), math.copysign(1, y)
    steps = 8 if corner > 12 else 1
    b.box(x, y, 0.11, w, w, 9, shops, corner, steps)
    b.box(x, y, 9, w, w, h - 9, m, corner, steps)
    for z in [8.5, 9.5, h - 2, h - 0.6]:
        b.box(x, y, z, w + 0.85, w + 0.85, 0.58, trim, corner, steps)
        b.box(x, y, z - 0.25, w + 0.97, w + 0.97, 0.2, strip, corner, steps)
    for i in range(-4, 5):
        for u, v in [(i * 6.5, -bDir * w / 2), (-a * w / 2, i * 6.5)]:
            b.box(x + u, y + v, 0.11, 0.78, 0.78, h - 1, trim)
    # Street-level display windows, piers, lintels and set-back doorways.
    for i in range(-8, 9):
        for u, v in [(i * 3.25, -bDir * w / 2), (-a * w / 2, i * 3.25)]:
            horizontal = abs(u) < w / 2
            dx, dy = (3.11, 0.25) if horizontal else (0.25, 3.11)
            b.box(x + u, y + v, 0.32, dx, dy, 5.57, steel if i % 4 else shops)
            b.box(x + u, y + v, 0.18, dx + 0.03, dy + 0.03, 0.25, charcoal)
            b.box(x + u, y + v, 5.84, dx + 0.06, dy + 0.06, 0.13, strip)
    for z in range(12, h - 3, 5):
        b.box(x, y, z, w + 0.31, w + 0.31, 0.34, trim, corner, steps)
        b.box(x, y, z - 0.24, w + 0.24, w + 0.24, 0.22, steel, corner, steps)
    for z in [6.2, 6.57]:
        b.box(
            x, y, z, w + 7, w + 7, 0.31, trim if z == 6.2 else aqua, corner + 2, steps
        )
    # Corner-facing retail fascia and a horizontal public nameplate.
    for i in [-1, 1]:
        b.box(x + i * 18, y, h, 14, 10, 1.4, roof)
        for k in range(4):
            b.box(x + i * 18 + k * 3 - 4.5, y, h + 1.4, 2.5, 5, 1.4, silver)
    orientation = math.atan2(-a, bDir)
    offset = w / 2 - corner * (0.293 if steps > 1 else 0.5) + 0.54
    sign(b, name, x - a * offset, y - bDir * offset, h - 9, 17, 4, orientation)
    place(b.mesh())


mall("德 基 广 场", 85, 85, 32, aqua, gold, 16)
mall("金 陵 饭 店", -85, 85, 19, cream, white, 12)
mall("南 京 新 百", 85, -85, 45, sky, silver, 19)
mall("中 央 商 场", -85, -85, 38, cream, gold, 14)
tower("Deji II", 108, 105, 39, 43, 32, 326, sky, 7, 4)
tower("Deji I", 63, 86, 36, 48, 32, 180, aqua, 5)
tower("Asia Pacific", -108, 108, 42, 42, 19, 242, steel, 5)
tower("Xinbai", 98, -102, 49, 45, 45, 188, aqua, 7, 4)
tower("Central Office", -100, -101, 45, 49, 38, 220, steel, 5)
hotel = Batch("Jinling Hotel")
hotel.box(-71, 67, 19, 51, 33, 82.6, jade, 6)
for i in range(24):
    hotel.box(-71, 67, 19 + i * 3.5, 51.6, 33.6, 0.82, white, 6)
for x in (-91, -51):
    hotel.box(x, 67, 19, 3.4, 34, 82.6, white, 0.65)
for z, r, h, m in [
    (101.6, 14, 1, white),
    (102.6, 12.5, 1.2, steel),
    (103.8, 15, 0.9, white),
    (104.7, 14, 3.7, jade),
    (108.4, 15, 0.75, white),
    (109.15, 14, 1.25, cream),
]:
    hotel.rod((-71, 67, z), (-71, 67, z + h), r, m, n=48)
sign(hotel, "金 陵 饭 店", -71, 49.95, 96, 17, 4)
place(hotel.mesh())


def subway():
    b = Batch("Xinjiekou Metro")
    b.box(0, 0, 0.11, 5.3, 11, 0.26, charcoal)
    for i in range(6):
        y = i * 2 - 5
        h = 3.8 - 0.12 * y
        for x in (-2.4, 2.4):
            b.box(x, y, 0.25, 0.18, 0.18, h - 0.25, silver)
        b.box(0, y, h, 5.2, 0.17, 0.18, silver)
        if i < 5:
            b.face(
                [
                    (-2.6, y, h + 0.12),
                    (2.6, y, h + 0.12),
                    (2.6, y + 2, h - 0.12),
                    (-2.6, y + 2, h - 0.12),
                ],
                aqua,
            )
            for x in (-2.4, 2.4):
                b.box(x, y + 1, 0.38, 0.08, 2, h - 0.46, sky)
    for x in (-1.95, -0.42, 0.42, 1.95):
        b.rod((x, -4, 1.37), (x, 2, 0.24), 0.09, charcoal)
    b.box(0, -5, 3.26, 5.25, 0.36, 1.23, charcoal)
    sign(b, "新街口站", 0, -5.19, 3.31, 4.5, 1)
    data = b.mesh()
    for side in [-1, 1]:
        for d in [-1, 1]:
            place(data, side * 31, d * 65, 0 if d > 0 else pi)


subway()
bark = material("Plane bark", "928370", 0.89)
leaves = [
    material("Leaves" + str(i), c, 0.85)
    for i, c in enumerate(("486331", "729246", "365e38", "8ca653"))
]


def plane_tree(kind):
    b = Batch("Platanus " + str(kind))
    b.box(0, 0, 0.11, 2.6, 2.6, 0.32, cream)
    b.box(0, 0, 0.43, 2.22, 2.22, 0.1, lawn)
    b.rod((0, 0, 0.48), (0.07, 0.1, 3.3), 0.3, bark, 0.19)
    for i in range(7):
        a = i * 2.4
        radius = rng.uniform(1.1, 2.45)
        h = rng.uniform(5.25, 7.8)
        end = (radius * cos(a), radius * sin(a), h)
        middle = (end[0] * 0.63, end[1] * 0.63, 4.15)
        b.rod((0.07, 0.1, 2.65), middle, 0.16, bark, 0.12, 6)
        b.rod(middle, end, 0.12, bark, 0.05, 6)
        b.orb(*end, 1.94, 1.92, 2.15, leaves[(i + kind) % 3], 10, 0.28)
        for j in range(4):
            b.orb(
                end[0] + 1.38 * cos(a + j),
                end[1] + 1.38 * sin(a + j),
                h + 0.38 * j,
                1,
                1.05,
                1.12,
                rng.choice(leaves),
                6,
                0.28,
            )
    return b.mesh()


trees = [plane_tree(i) for i in range(3)]
for sx in (-1, 1):
    for sy in (-1, 1):
        for along in [45, 54, 76, 88, 100, 112, 124, 136, 195, 209, 223, 237]:
            for x, y in [(24, along), (along, 24)]:
                if not blocked.intersects(sh.Point(sx * x, sy * y).buffer(6.1)):
                    place(
                        rng.choice(trees),
                        sx * x,
                        sy * y,
                        rng.uniform(0, pi * 2),
                        rng.uniform(0.82, 1.12),
                    )
        place(trees[0], sx * 34, sy * 34)
        for x, y in [(211, 88), (94, 211), (213, 211)]:
            b = Batch("Office podium")
            b.box(sx * x, sy * y, 0.11, 49, 55, 16, shops, 5)
            b.box(sx * x, sy * y, 16, 49.5, 55.5, 1, cream, 5)
            place(b.mesh())
            tower(
                "Business centre",
                sx * x,
                sy * y,
                37,
                38,
                17,
                rng.randint(65, 124),
                rng.choice([steel, sky, jade]),
            )


def background(facade):
    b = Batch("CBD " + facade.name)
    b.box(0, 0, -0.08, 34, 34, 98, facade, 2)
    b.box(0, 0, 97.92, 34.2, 34.2, 1.08, roof, 2)
    b.box(0, 0, 99, 16, 19, 4, roof)
    return b.mesh()


skyline = [background(m) for m in (steel, sky, aqua, jade)]
for x in range(-450, 451, 50):
    for y in range(-450, 451, 50):
        if max(abs(x), abs(y)) < 300 or rng.random() < 0.24:
            continue
        if blocked.intersects(sh.box(x - 24, y - 24, x + 24, y + 24)):
            continue
        place(
            rng.choice(skyline),
            x + rng.uniform(-3, 3),
            y + rng.uniform(-3, 3),
            scale=(
                rng.uniform(0.71, 1.15),
                rng.uniform(0.74, 1.14),
                rng.uniform(0.42, 1.92),
            ),
        )


def verify():
    # Conservative convex hull for each structure including roof overhangs,
    # and exact triangles for the perforated plaza surface.
    bpy.context.view_layer.update()
    checked = 0
    for obj in bpy.context.scene.objects:
        if obj.name == "Subgrade":
            continue
        coords = [tuple(obj.matrix_world @ v.co)[:2] for v in obj.data.vertices]
        if obj.name == "Plaza":
            shapes = [
                sh.Polygon([coords[i] for i in p.vertices]) for p in obj.data.polygons
            ]
        else:
            shapes = [sh.MultiPoint(coords).convex_hull]
        for shape in shapes:
            if blocked.intersects(shape):
                raise ValueError(
                    f"{obj.name}: intrusion at {shape.intersection(blocked).bounds}"
                )
            checked += 1
    print(f"Checked {checked} footprints. No road or extension corridor intersections.")


verify()
# Blender groups repeated children of a common parent into EXT_mesh_gpu_instancing.
instances = bpy.data.objects.new("Street furniture and skyline", None)
bpy.context.collection.objects.link(instances)
for obj in bpy.context.scene.objects:
    if obj.data and obj.data.users > 1:
        obj.parent = instances
bpy.ops.export_scene.gltf(
    filepath=str(OUT),
    export_format="GLB",
    export_yup=True,
    export_gpu_instances=True,
    export_animations=False,
    export_cameras=False,
    export_lights=False,
)
with OUT.open("rb") as f:
    f.seek(12)
    length = struct.unpack("<I", f.read(4))[0]
    f.seek(20)
    doc = json.loads(f.read(length))
vertices = sum(
    doc["accessors"][p["attributes"]["POSITION"]]["count"]
    for mesh in doc["meshes"]
    for p in mesh["primitives"]
)
print(
    "Stats",
    OUT.stat().st_size,
    "bytes",
    len(doc["meshes"]),
    "meshes",
    vertices,
    "vertices",
    len(doc["materials"]),
    "materials",
)
