"""Build the Movara Xinjiekou demonstration scene with Blender 5.3.

Run from the repository root with movara-server running. See docs/zh/workbench.md.
All meshes are in metres, north +Y. Sources of dimensions and deviations from
the physical site are documented alongside the example.
"""

import argparse
import json
import math
import random
import struct
import sys
from pathlib import Path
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
# Opaque facade solids have outward winding. Cull their interior faces in
# the main pass and mirrors. Glass canopies and signs are seen from both sides.
for wall in (
    jade,
    sky,
    steel,
    aqua,
    shops,
    cream,
    white,
    silver,
    charcoal,
    gold,
    roof,
    strip,
):
    wall.use_backface_culling = True
CC0 = ROOT / "app/public/assets/cc0"
import numpy as np
from PIL import ImageChops, ImageEnhance


def scan(name, channel):
    with Image.open(CC0 / f"{name}_{channel}.webp") as img:
        return img.convert("RGB")


def pbr(m, source="concrete_wall_004", diff=None, strength=0.38, roughness=None):
    """Use OpenGL tangents and linear data maps, sharing scan images across surfaces."""
    if diff is not None:
        map_texture(m, diff, "Base Color")
    bsdf = m.node_tree.nodes["Principled BSDF"]
    for channel in ("nor_gl", "Rough"):
        node = m.node_tree.nodes.new("ShaderNodeTexImage")
        path = CC0 / f"{source}_{channel}.webp"
        if roughness is not None and channel == "Rough":
            path = CACHE / (m.name + "-rough.png")
            roughness.save(path)
        node.image = bpy.data.images.load(str(path), check_existing=True)
        node.image.colorspace_settings.name = "Non-Color"
        if channel == "nor_gl":
            normal = m.node_tree.nodes.new("ShaderNodeNormalMap")
            normal.inputs["Strength"].default_value = strength
            m.node_tree.links.new(node.outputs[0], normal.inputs["Color"])
            m.node_tree.links.new(normal.outputs[0], bsdf.inputs["Normal"])
        else:
            m.node_tree.links.new(node.outputs[0], bsdf.inputs["Roughness"])
    return m


def glass_material():
    m = material("Low iron glass", "8bb6c7", 0.105, 0.34)
    m.node_tree.nodes["Principled BSDF"].inputs["Alpha"].default_value = 0.27
    m.surface_render_method = "BLENDED"
    return m


glass = glass_material()
lamp = material("Windows Lamp", "fff2d2", 0.25, 0.08, 8)
soil = pbr(material("Loam", "403027"), "grass_ground", strength=1)
pbr(cream)
pbr(white, strength=0.14)
pbr(lawn, "grass_ground", scan("grass_ground", "Diffuse"), 0.85)
pbr(
    dark,
    strength=0.13,
    roughness=scan("concrete_wall_004", "Rough")
    .convert("L")
    .point(lambda x: x * 0.25 + 12),
)
noise = np.random.default_rng(1912)


def stone_noise(size):
    data = np.zeros((size, size))
    for n, weight in [(16, 0.35), (64, 0.23), (256, 0.14), (size, 0.28)]:
        data += (
            np.asarray(
                Image.fromarray(noise.normal(0, 1, (n, n)).astype(np.float32)).resize(
                    (size, size), Image.Resampling.BICUBIC
                )
            )
            * weight
        )
    return data


oxidation = stone_noise(1024)
copper = np.clip(oxidation[..., None] * [49, 26, 16] + [142, 97, 60], 0, 255)
copper[oxidation < -0.78] = [63, 88, 74]
bronze.node_tree.nodes["Principled BSDF"].inputs["Metallic"].default_value = 0.82
pbr(
    bronze,
    diff=Image.fromarray(copper.astype(np.uint8)),
    strength=0.19,
    roughness=Image.fromarray(np.clip(99 - oxidation * 39, 52, 155).astype(np.uint8)),
)
tiles = Image.new("RGB", (2048, 2048))
td = ImageDraw.Draw(tiles)
for y in range(0, 2048, 128):
    for x in range(0, 2048, 128):
        border = x in (0, 1920) or y in (0, 1920)
        v = rng.randint(125, 138) if border else rng.randint(201, 229)
        td.rectangle((x, y, x + 127, y + 127), fill="#706f6a")
        td.rectangle((x + 2, y + 2, x + 126, y + 126), fill=(v, v - 3, v - 7))
for inset in (88, 239):
    td.rectangle((inset, inset, 2047 - inset, 2047 - inset), outline="#e4d9ba", width=9)
td.polygon(
    [(1024, 640), (1408, 1024), (1024, 1408), (640, 1024)], outline="#928d84", width=30
)
pbr(
    plaza,
    "concrete_pavement_02",
    ImageChops.multiply(
        tiles,
        ImageEnhance.Brightness(
            scan("concrete_pavement_02", "Diffuse").resize(tiles.size)
        ).enhance(1.24),
    ),
    0.68,
)


def anchor(kind, x, y, z, **attrs):
    node = bpy.data.objects.new(kind, None)
    bpy.context.collection.objects.link(node)
    node.location = (x, y, z)
    node["movara"] = kind
    for key, value in attrs.items():
        node[key] = value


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

    def slab(self, path, z, top, m, tile=None):
        if tile is None:
            tile = (29, 25) if m in (jade, sky, steel, aqua, shops) else (4, 4)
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
            w = max(1, round(2 * pi * r / 4))
            u0, u1 = (i - 1) * w / n, i * w / n
            h = axis.length / 4
            self.face(
                [lo[i - 1], lo[i], hi[i], hi[i - 1]],
                m,
                [(u0, 0), (u1, 0), (u1, h), (u0, h)],
            )

    def orb(self, x, y, z, a, b, c, m, n=10, jitter=0, *, floor=-math.inf):
        prev = []
        for j in range(n // 2 + 1):
            lat = j * 2 * pi / n - pi / 2
            ring = []
            for i in range(n):
                theta = i * 2 * pi / n + j * 0.23
                r = cos(lat) * (1 + rng.uniform(-jitter, jitter))
                ring.append(
                    (x + a * r * cos(theta), y + b * r * sin(theta), z + c * sin(lat))
                )
            # Retain the band crossing the ground, omit only fully buried faces.
            if j and ring[0][2] > floor:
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
        if any(
            any(node.type == "TEX_IMAGE" for node in m.node_tree.nodes)
            for m in self.mats
        ):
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


metro_holes = sh.union_all(
    [
        sh.box(s * 31 - 2.21, d * 65 - 4.72, s * 31 + 2.21, d * 65 + 4.72)
        for s in [-1, 1]
        for d in [-1, 1]
    ]
)


def paving():
    ground = Batch("Subgrade")
    # The renderer puts grass at -6 cm. Leave one centimetre of depth separation.
    for t in sh.constrained_delaunay_triangles(
        sh.box(-540, -540, 540, 540).difference(metro_holes)
    ).geoms:
        ground.face(
            [(x, y, -0.05) for x, y in list(sh.orient_polygons(t).exterior.coords)[:3]],
            roof,
        )
    place(ground.mesh())
    stone = Batch("Plaza")
    for x in (-1, 1):
        for y in (-1, 1):
            parcel = sh.box(
                min(0, x * 246), min(0, y * 246), max(0, x * 246), max(0, y * 246)
            )
            polygon = (
                parcel.difference(metro_holes)
                .difference(sh.Point(0, 0).buffer(18))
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


def finish(batch, subdivide=False, bevel=0.0):
    import bmesh

    obj = place(batch.mesh())
    bm = bmesh.new()
    bm.from_mesh(obj.data)
    bmesh.ops.remove_doubles(bm, verts=bm.verts[:], dist=0.00001)
    bm.to_mesh(obj.data)
    bm.free()
    if subdivide:
        mod = obj.modifiers.new("Cast surface", "SUBSURF")
        mod.subdivision_type = "CATMULL_CLARK"
        mod.levels = 2
        mod.render_levels = 2
    else:
        mod = obj.modifiers.new("Dressed edges", "BEVEL")
        mod.width = bevel
        mod.segments = 3
        mod.limit_method = "ANGLE"
    bpy.context.view_layer.objects.active = obj
    bpy.ops.object.modifier_apply(modifier=mod.name)
    if subdivide:
        for f in obj.data.polygons:
            f.use_smooth = True
    return obj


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
                    8,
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
    for poly in flowers.polygons:
        poly.use_smooth = True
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
            b.rod((x, y, 1.12), (x, y, 1.37), 0.12, lamp)
            anchor("lamp", x, y, 1.24, radius=7.0, yaw=a, intensity=0.68)
            b.rod((x, y, 1.37), (x, y, 1.42), 0.15, dark)
    place(b.mesh())
    b = Batch("Memorial steps")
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
    finish(b, bevel=0.025)
    b = Batch("Dedication")
    for x in [-1.3, 1.3]:
        b.box(x, -1.488, 2.43, 0.036, 0.04, 1.98, gold)
    for z in [2.43, 4.41]:
        b.box(0, -1.488, z, 2.62, 0.04, 0.036, gold)
    sign(b, "孙中山先生", 0, -1.50, 3.42, 2.55, 0.64, bg="#402d29")
    sign(b, "1866 – 1925", 0, -1.50, 2.82, 1.82, 0.38, bg="#402d29")

    place(b.mesh())
    b = Batch("Sun Yat-sen bronze")

    # Horizontal contours run from hem to shoulder. South is the front.
    def loft(sections, material=bronze, relief=None, count=32):
        prior, bottom = None, 0
        for z, x, y, width, depth in sections:
            ring = []
            for i in range(count):
                angle = math.tau * i / count
                dx, dy = math.sin(angle), -math.cos(angle)
                offset = relief(dx, z) if relief and dy < 0 else 0
                ring.append((x + width * dx, y + depth * dy + offset, z))
            if prior is None:
                b.face(list(reversed(ring)), material)
            else:
                for i in range(count):
                    j = (i + 1) % count
                    u, v = i / count, (i + 1) / count
                    b.face(
                        [prior[i], prior[j], ring[j], ring[i]],
                        material,
                        [(u, bottom), (v, bottom), (v, z), (u, z)],
                    )
            bottom, prior = z, ring
        b.face(ring, material)

    def profile(rows, **kwargs):
        loft([(z, 0, y, w, d) for z, y, w, d in rows], **kwargs)

    for side in [-1, 1]:
        x, y = side * 0.33, -side * 0.36
        b.orb(x, y - 0.13, 5.53, 0.227, 0.46, 0.16, patina, 16)
        loft(
            [
                (z, x, y * f, r, d)
                for z, f, r, d in [
                    (5.55, 1, 0.24, 0.26),
                    (5.62, 1, 0.26, 0.27),
                    (5.7, 1, 0.22, 0.2),
                    (5.8, 1, 0.265, 0.24),
                    (6.45, 0.88, 0.245, 0.245),
                    (6.81, 0.72, 0.275, 0.31),
                    (6.94, 0.64, 0.255, 0.28),
                    (7.25, 0.45, 0.29, 0.31),
                    (7.9, 0, 0.32, 0.33),
                ]
            ]
        )
    profile(
        [
            (6.9, 0.09, 0.79, 0.66),
            (6.93, 0.09, 0.8, 0.66),
            (7.2, 0.08, 0.77, 0.63),
            (8.19, 0, 0.65, 0.47),
            (8.33, 0, 0.64, 0.48),
            (8.4, 0, 0.67, 0.5),
            (8.56, 0, 0.64, 0.46),
            (9.1, -0.01, 0.715, 0.51),
            (9.52, 0, 0.84, 0.48),
            (9.68, 0, 0.79, 0.43),
            (9.79, 0, 0.64, 0.39),
            (9.91, 0, 0.3, 0.31),
        ],
        relief=lambda x, z: (
            -0.027 * math.exp(-180 * x * x) - max(0, 8.4 - z) * 0.03 * math.cos(14 * x)
        ),
        count=48,
    )
    for z, d in [(9.55, 0.487), (9.22, 0.51), (8.89, 0.51), (8.56, 0.47), (8.23, 0.48)]:
        b.orb(0, -d - 0.017, z, 0.049, 0.033, 0.049, patina)
    for side in [-1, 1]:
        reach = 0.84 if side < 0 else 0.35
        loft(
            [
                (z, side * x, y, w, d)
                for z, x, y, w, d in [
                    (7.91, 0.84, -reach, 0.152, 0.16),
                    (7.95, 0.84, -reach, 0.16, 0.17),
                    (8.03, 0.85, -reach + 0.035, 0.155, 0.17),
                    (8.36, 0.92, -reach * 0.64, 0.19, 0.226),
                    (8.64, 0.965, -reach * 0.26, 0.213, 0.23),
                    (8.73, 0.947, -reach * 0.23, 0.187, 0.213),
                    (8.85, 0.94, -0.12, 0.215, 0.24),
                    (9.35, 0.838, 0, 0.246, 0.327),
                    (9.59, 0.756, 0, 0.25, 0.31),
                    (9.74, 0.634, 0, 0.19, 0.22),
                    (9.78, 0.54, 0, 0.14, 0.16),
                ]
            ]
        )
        loft(
            [
                (z, side * 0.84, -reach + y, w, d)
                for z, y, w, d in [
                    (7.59, -0.1, 0.076, 0.1),
                    (7.68, -0.1, 0.111, 0.147),
                    (7.83, -0.08, 0.129, 0.163),
                    (7.91, -0.05, 0.108, 0.101),
                    (8.06, 0, 0.11, 0.098),
                ]
            ]
        )
        b.orb(side * 0.757, -reach - 0.165, 7.774, 0.066, 0.076, 0.132, bronze)
    b.rod((-0.81, -1.01, 5.38), (-0.84, -1.01, 7.81), 0.034, patina, 0.047, 12)
    b.rod((-0.84, -1.05, 7.81), (-0.84, -0.77, 7.81), 0.063, patina)
    profile([(9.7, 0, 0.28, 0.27), (10, 0, 0.25, 0.25), (10.4, -0.03, 0.245, 0.25)])
    profile(
        [
            (9.82, 0, 0.364, 0.362),
            (9.91, 0, 0.339, 0.337),
            (10.047, 0, 0.3, 0.3),
            (10.07, 0, 0.301, 0.301),
        ],
        material=patina,
    )

    # Relief on the same continuous facial surface as the brow, cheeks and jaw.
    def face(x, z):
        def bump(cx, cz, w, d):
            return math.exp(-(((abs(x) - cx) / w) ** 2) - ((z - cz) / d) ** 2)

        return (
            0.034 * bump(0.35, 10.565, 0.195, 0.042)
            - 0.033 * bump(0.36, 10.63, 0.27, 0.039)
            - 0.035 * bump(0.53, 10.453, 0.23, 0.065)
            - 0.08 * bump(0, 10.53, 0.135, 0.116)
            - 0.115 * bump(0, 10.425, 0.19, 0.04)
            - 0.032 * bump(0.162, 10.423, 0.114, 0.03)
            - 0.018 * bump(0, 10.315, 0.243, 0.017)
            - 0.021 * bump(0, 10.19, 0.32, 0.05)
        )

    profile(
        [
            (10.11, -0.143, 0.133, 0.169),
            (10.155, -0.144, 0.209, 0.243),
            (10.21, -0.111, 0.273, 0.286),
            (10.28, -0.083, 0.307, 0.318),
            *[
                (10.30 + 0.015 * i, -0.063, 0.322 + 0.05 * min(i / 10, 1), 0.347)
                for i in range(25)
            ],
            (10.76, -0.043, 0.378, 0.366),
            (10.89, -0.014, 0.36, 0.335),
            (11.03, 0, 0.29, 0.28),
            (11.092, 0, 0.12, 0.11),
        ],
        relief=face,
        count=64,
    )
    for s in [-1, 1]:
        b.orb(s * 0.364, -0.035, 10.477, 0.058, 0.087, 0.125, bronze, 14)
        b.orb(s * 0.131, -0.361, 10.554, 0.071, 0.019, 0.014, patina, 12)
        b.rod(
            (0, -0.423, 10.369), (s * 0.161, -0.377, 10.329), 0.031, patina, 0.023, 12
        )
    profile(
        [
            (10.807, 0.052, 0.375, 0.292),
            (10.92, 0.005, 0.376, 0.364),
            (11.045, 0.004, 0.316, 0.309),
            (11.113, 0, 0.158, 0.133),
            (11.12, 0, 0.05, 0.05),
        ],
        material=patina,
    )
    obj = finish(b, subdivide=True)
    low, high = [fn(v.co.z for v in obj.data.vertices) for fn in (min, max)]
    for v in obj.data.vertices:
        v.co.z = 5.37 + (v.co.z - low) * 5.75 / (high - low)


monument()


def perimeter(path, spacing):
    for i, (x, y) in enumerate(path):
        a, b = path[i - 1]
        n = max(1, round(math.hypot(a - x, b - y) / spacing))
        for k in range(n):
            yield x + (a - x) * k / n, y + (b - y) * k / n


def tower(name, x, y, w, d, base, top, m, cut=3, steps=1):
    b = Batch(name)
    crown = top - 6
    b.box(x, y, base, w, d, crown - base, m, cut, steps)
    spacing = 3.8 if top > 120 else 4.2
    floors = round((crown - base) / spacing)
    for j in range(1, floors):
        level = base + (crown - base) * j / floors
        b.box(x, y, level, w + 0.42, d + 0.42, 0.19, silver, cut, steps)
        if j % 6 == 0:
            b.box(x, y, level - 0.59, w + 0.28, d + 0.28, 0.51, charcoal, cut, steps)
    for px, py in perimeter(rect(x, y, w, d, cut, steps), 2.25):
        b.box(px, py, base, 0.24, 0.24, crown - base, silver)
    for off in (-7, 7):
        b.box(x + off, y, top, 4, 8, 1.1, charcoal)
        b.rod((x + off, y, top + 1), (x + off, y - 6, top + 2), 0.12, silver)
        b.rod((x + off, y - 6, top + 2), (x + off, y - 6, top + 0.6), 0.06, silver)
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
    b.box(x, y, 0.11, w - 3, w - 3, 8.89, shops, corner - 1.5, steps)
    b.box(x, y, 9, w, w, h - 9, m, corner, steps)
    path = rect(x, y, w, w, corner, steps)
    # A single thin glazing skin surrounds recessed retail bays. Each opening
    # has a real floor, light shelf, display plinth and a separate back wall.
    for i, (ax, ay) in enumerate(path):
        bx, by = path[i - 1]
        length = math.hypot(ax - bx, ay - by)
        ux, uy = (ax - bx) / length, (ay - by) / length
        bays = max(1, round(length / 4))

        def point(t, inset, z, bx=bx, by=by, ux=ux, uy=uy):
            return bx + ux * t - uy * inset, by + uy * t + ux * inset, z

        for j in range(bays):
            lo, hi = length * j / bays, length * (j + 1) / bays
            mid = (lo + hi) / 2
            for depth, bottom, top, mat in [
                (1.465, 0.24, 5.78, lit if j % 3 else cream),
                (0, 0.24, 5.8, glass),
                (0.12, 6.75, 8.55, steel),
            ]:
                b.face(
                    [
                        point(lo, depth, bottom),
                        point(hi, depth, bottom),
                        point(hi, depth, top),
                        point(lo, depth, top),
                    ],
                    mat,
                    [(0, 0), (1, 0), (1, 1), (0, 1)],
                )
            for t in (lo, mid):
                b.rod(point(t, 0.014, 0.13), point(t, 0.014, 5.9), 0.056, charcoal)
            if j % 2 == 0:
                b.rod(
                    point(lo, -0.24, 0.11), point(lo, -0.24, 8.8), 0.39, cream, 0.31, 16
                )
                b.rod(point(lo, -0.24, 0.11), point(lo, -0.24, 0.57), 0.46, dark, n=16)
                b.rod(point(lo, -0.24, 5.9), point(lo, -0.24, 6.3), 0.46, gold, n=16)
            for t in [lo, mid]:
                # Terminate inside the coping, below the roof surface.
                b.box(*point(t, 0, 9.1), 0.22, 0.22, h - 9.4, trim)
            if j % 4 != 0:
                b.box(*point(mid, 0.73, 0.16), 0.86, 0.86, 0.68, cream, 0.04)
                b.box(
                    *point(mid, 0.73, 0.84),
                    0.49,
                    0.49,
                    0.83,
                    gold if j % 2 else charcoal,
                    0.12,
                )
                b.box(*point(mid, 0.73, 1.67), 0.6, 0.6, 0.06, strip)
            else:
                for t in [mid - 0.18, mid + 0.18]:
                    b.rod(point(t, -0.12, 1), point(t, -0.12, 2.1), 0.028, gold)
            b.rod(point(lo, 0, 6.22), point(lo, -3.3, 6.22), 0.09, trim)
            b.rod(point(lo, 0, 8.3), point(lo, -3.2, 6.27), 0.028, silver)
        for z, r, mat in [(6.18, 3.3, glass), (6.51, 2.5, glass), (0.14, 0.25, cream)]:
            b.face(
                [
                    point(0, -r, z),
                    point(length, -r, z),
                    point(length, 1.55, z),
                    point(0, 1.55, z),
                ],
                mat,
            )
            b.rod(point(0, -r, z), point(length, -r, z), 0.089, trim)
            b.rod(point(0, -r, z - 0.09), point(length, -r, z - 0.09), 0.046, strip)
    for z in [5.8, 8.5, 9.5, h - 2, h - 0.6]:
        b.box(x, y, z, w + 0.85, w + 0.85, 0.58, trim, corner, steps)
        b.box(x, y, z - 0.25, w + 0.97, w + 0.97, 0.2, strip, corner, steps)
    for px, py in perimeter(rect(x, y, w - 2, w - 2, corner, steps), 3):
        b.rod((px, py, h), (px, py, h + 1.25), 0.05, silver)
    for z in (h + 0.7, h + 1.2):
        for i, p in enumerate(path):
            b.rod((*path[i - 1], z), (*p, z), 0.055, silver)
    for k in [-1, 1]:
        b.rod((x + k * 9, y + 12, h), (x + k * 9, y + 12, h + 4), 3.2, roof, 2.6, 20)
        b.rod(
            (x + k * 9, y + 12, h + 4),
            (x + k * 9, y + 12, h + 4.25),
            2.73,
            charcoal,
            n=20,
        )
    for z in range(12, h - 3, 5):
        b.box(x, y, z, w + 0.31, w + 0.31, 0.34, trim, corner, steps)
        b.box(x, y, z - 0.24, w + 0.24, w + 0.24, 0.22, steel, corner, steps)
    if x < 0 and y > 0:
        for dx in (-2, 2):
            for j in range(24):
                t = j * pi / 12
                hotel_x = x + dx + 1.63 * cos(t)
                hotel_y = y - 46.3 + 1.63 * sin(t)
                if j % 3 == 0:
                    b.rod((hotel_x, hotel_y, 0.12), (hotel_x, hotel_y, 4.5), 0.05, gold)
            b.rod((x + dx, y - 46.3, 0.12), (x + dx, y - 46.3, 4.4), 1.62, glass, n=32)
            b.rod((x + dx, y - 46.3, 4.4), (x + dx, y - 46.3, 4.66), 1.72, gold, n=32)
            for i in range(3):
                t = i * pi * 2 / 3
                b.rod(
                    (x + dx, y - 46.3, 2.2),
                    (x + dx + 1.62 * cos(t), y - 46.3 + 1.62 * sin(t), 2.2),
                    0.05,
                    silver,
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
hotel.box(-71, 67, 19, 51, 33, 82.4, jade, 6)
hotel.box(-71, 67, 101.35, 51.6, 33.6, 0.25, white, 6)
for i in range(24):
    hotel.box(-71, 67, 19 + i * 3.5, 51.6, 33.6, 0.82, white, 6)
for px, py in perimeter(rect(-71, 67, 51, 33, 6), 2.8):
    hotel.box(px, py, 19, 0.39, 0.39, 82.6, white)
for px, py in rect(-71, 67, 51, 33, 6):
    hotel.box(px, py, 19, 1.2, 1.2, 82.6, white)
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
for i in range(48):
    t = i * pi / 24
    hotel.box(-71 + 14 * cos(t), 67 + 14 * sin(t), 104.7, 0.16, 0.16, 3.7, silver)
sign(hotel, "金 陵 饭 店", -71, 49.95, 96, 17, 4)
place(hotel.mesh())


def subway():
    b = Batch("Xinjiekou Metro")
    for i in range(21):
        b.box(0, -4.5 + i * 0.45, -3.55, 4.45, 0.455, 3.66 - i * 0.158, cream)
        b.box(0, -4.72 + i * 0.45, 0.109 - i * 0.158, 4.45, 0.052, 0.02, strip)
    for x in [-2.33, 2.33]:
        b.box(x, 0, -3.6, 0.26, 10.5, 3.98, dark)
        b.rod((x, -4.8, 1.37), (x, 4.8, 1.37), 0.058, silver)
    b.box(0, 4.8, -3.6, 5, 0.24, 4.1, cream)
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
                glass,
            )
            for x in (-2.4, 2.4):
                b.rod((x, y, h), (x, y + 2, h - 0.24), 0.1, silver)
                b.rod((x, y, 0.4), (x, y + 2, h - 0.24), 0.04, charcoal)
                b.box(x, y + 1, 0.38, 0.08, 2, h - 0.46, glass)
    for x in (-1.95, -0.42, 0.42, 1.95):
        b.rod((x, -4, 1.37), (x, 2, 0.24), 0.09, charcoal)
    b.box(0, -5, 3.26, 5.25, 0.36, 1.23, charcoal)
    sign(b, "新街口站", 0, -5.21, 3.31, 4.5, 1, bg="#006d7b")
    data = b.mesh()
    for side in [-1, 1]:
        for d in [-1, 1]:
            place(data, side * 31, d * 65, 0 if d > 0 else pi)


subway()


def tree_pit():
    b = Batch("Granite tree pit")
    for s in (-1, 1):
        b.box(s * 0.735, 0, 0.11, 0.13, 1.6, 0.14, cream, 0.025, 3)
        b.box(0, s * 0.735, 0.11, 1.34, 0.13, 0.14, cream, 0.025, 3)
    surface = 0.186
    b.box(0, 0, 0.11, 1.34, 1.34, surface - 0.11, soil)
    for i in range(56):
        a = 2 * pi * i / 56
        r = rng.uniform(0.32, 0.64)
        b.orb(
            r * cos(a),
            r * sin(a),
            surface,
            0.034,
            0.028,
            0.017,
            roof if i % 3 else soil,
            6,
            floor=surface,
        )
    return b.mesh()


def standard():
    b = Batch("Lantern")
    for h, t, r, top, mat in [
        (0.11, 0.21, 0.4, 0.4, dark),
        (0.21, 0.31, 0.32, 0.32, silver),
        (0.31, 1.1, 0.235, 0.192, charcoal),
        (1.1, 1.19, 0.2, 0.2, gold),
        (1.19, 9, 0.155, 0.088, charcoal),
        (9, 9.15, 0.106, 0.106, silver),
    ]:
        b.rod((0, 0, h), (0, 0, t), r, mat, top, 16)
    for i in range(8):
        a = i * pi / 4
        b.rod(
            (0.27 * cos(a), 0.27 * sin(a), 0.31),
            (0.27 * cos(a), 0.27 * sin(a), 0.37),
            0.025,
            dark,
            n=6,
        )
    for i in range(10):

        def curve(u):
            return (0, -3.4 * u, 8.36 + 1.19 * (1 - (1 - u) ** 3))

        b.rod(curve(i / 10), curve((i + 1) / 10), 0.077, charcoal)
    b.rod((0, 0, 9.1), (0, -1.96, 9.48), 0.042, silver)
    b.box(0, -3.64, 9.43, 0.55, 1.28, 0.19, charcoal, 0.21, 5)
    b.box(0, -3.64, 9.37, 0.48, 1.11, 0.065, lamp, 0.14, 4)
    for i in range(7):
        b.box(0, -3.95 + i * 0.11, 9.61, 0.37, 0.041, 0.035, silver)
    return b.mesh()


wood = material("Teak", "ab7247", 0.6)


def seat(b, x, y):
    for s in [-1, 1]:
        b.box(x + s * 0.85, y, 0.11, 0.084, 0.52, 0.46, charcoal)
        b.box(x + s * 0.85, y + 0.2, 0.37, 0.075, 0.07, 0.72, charcoal)
        b.box(x + s * 0.85, y, 0.79, 0.084, 0.51, 0.06, charcoal)
    for j in range(5):
        b.box(x, y - 0.215 + j * 0.108, 0.563, 2.1, 0.095, 0.061, wood, 0.015)
    for j in range(3):
        b.box(x, y + 0.161, 0.74 + j * 0.12, 2.1, 0.05, 0.104, wood)


def furniture():
    b = Batch("Street seating")
    seat(b, 0, 0)
    for i, mat in enumerate([charcoal, steel]):
        x = 1.66 + 0.42 * i
        b.box(x, 0, 0.11, 0.38, 0.46, 0.83, mat, 0.055, 3)
        b.box(x, -0.235, 0.74, 0.25, 0.02, 0.116, dark)
        b.box(x, 0, 0.94, 0.4, 0.48, 0.06, silver, 0.06)
    b.box(-2, 0, 0.11, 1.38, 0.9, 0.54, cream, 0.08)
    b.box(-2, 0, 0.65, 1.28, 0.8, 0.06, soil)
    for i in range(45):
        b.orb(
            rng.uniform(-2.53, -1.47),
            rng.uniform(-0.3, 0.3),
            0.77,
            0.17,
            0.12,
            rng.uniform(0.12, 0.36),
            lawn,
            8,
        )
    s = Batch("Xinjiekou bus")
    for x in (-3, 0, 3):
        s.box(x, 0.7, 0.11, 0.13, 0.16, 3.03, charcoal)
        s.rod((x, 0.7, 2.5), (x, -0.81, 3.1), 0.055, silver)
    for x in [-1.5, 1.5]:
        seat(s, x, 0.25)
        s.box(x, 0.7, 0.34, 2.88, 0.023, 2.54, glass)
    s.box(0, 0, 3.14, 6.7, 2, 0.088, glass)
    s.box(0, -1, 2.69, 6.7, 0.14, 0.54, charcoal)
    sign(s, "新街口   ·   公交站", 0, -1.10, 2.74, 2.78, 0.43, bg="#1b4650")
    return b.mesh(), s.mesh()


pit = tree_pit()
pole = standard()
bench, bus = furniture()
# Local +X follows the kerb. Local -Y points toward the carriageway.
for vertical in (False, True):
    for line in (-165, 0, 165):
        main = line == 0
        for side in (-1, 1):
            yaw = (pi if side < 0 else 0) - (pi / 2 if vertical else 0)

            def at(distance, offset, line=line, side=side, vertical=vertical):
                lateral = line + side * offset
                return (lateral, distance) if vertical else (distance, lateral)

            edge = 18.4 if main else 14.9
            for t in range(-238, 239, 28):
                x, y = at(t, edge)
                if blocked.intersects(sh.Point(x, y).buffer(0.8)):
                    continue
                place(pole, x, y, yaw)
                anchor(
                    "lamp",
                    *at(t, edge - 3.64),
                    9.37,
                    radius=21.5 if main else 18.5,
                    yaw=yaw,
                    intensity=1.32,
                )
            for t in range(-236, 240, 11):
                x, y = at(t, edge + 4.3)
                if not main and side * line > 0 and abs(t) in range(49, 121):
                    continue
                if blocked.intersects(sh.Point(x, y).buffer(2.9)):
                    continue
                place(pit, x, y, yaw)
                anchor(
                    "tree",
                    x,
                    y,
                    0.186,
                    species=rng.choice([0, 1, 1]),
                    yaw=rng.uniform(0, 2 * pi),
                    radius=rng.uniform(2.1, 2.75),
                    height=rng.uniform(9.5, 12),
                    tint=rng.choice(["#d4d796", "#c5cc92", "#b8cfa1", "#c8d6ad"]),
                )
            if main:
                for t in [-101, 101]:
                    place(bus, *at(t, edge + 0.78), yaw)
                for t in [-68, 68, -214, 214]:
                    place(bench, *at(t, edge + 1.27), yaw)
for sx in (-1, 1):
    for sy in (-1, 1):
        x, y = 8.7 * sx, 8.7 * sy
        a = math.atan2(y, x) + pi / 2
        place(pole, x, y, a, 0.8)
        anchor(
            "lamp",
            x + 2.912 * cos(a - pi / 2),
            y + 2.912 * sin(a - pi / 2),
            7.496,
            radius=19.0,
            yaw=a,
            intensity=1.24,
        )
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
    for s in [-1, 1]:
        b.box(16.6 * s, 0, 99, 0.51, 32, 1.17, silver)
        b.box(0, 16.6 * s, 99, 32, 0.51, 1.17, silver)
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
        if obj.type == "EMPTY" or obj.name == "Subgrade":
            continue
        # Pole arms overhang the curb at 8 m. Check the whole base and
        # vertical shaft, including bolts, up to the start of the outreach.
        coords = [
            tuple(obj.matrix_world @ v.co)[:2]
            for v in obj.data.vertices
            if obj.data.name != "Lantern" or v.co.z < 8
        ]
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
# Keep dense fixtures in street-sized batches for camera and shadow culling.
groups = {}
for obj in list(bpy.context.scene.objects):
    if obj.data and obj.data.users > 1:
        group = "Street furniture and skyline"
        if obj.data in (pit, pole):
            x, y = obj.location.xy
            group = f"Street {round(x / 165)} {round(y / 165)}"
        if group not in groups:
            groups[group] = bpy.data.objects.new(group, None)
            bpy.context.collection.objects.link(groups[group])
        obj.parent = groups[group]
bpy.ops.export_scene.gltf(
    filepath=str(CACHE / OUT.name),
    export_format="GLB",
    export_yup=True,
    export_extras=True,
    export_image_format="WEBP",
    export_image_quality=92,
    export_gpu_instances=True,
    export_animations=False,
    export_cameras=False,
    export_lights=False,
)
(CACHE / OUT.name).replace(OUT)
with OUT.open("rb") as f:
    f.seek(12)
    length = struct.unpack("<I", f.read(4))[0]
    f.seek(20)
    doc = json.loads(f.read(length))
for kind in ["tree", "lamp"]:
    print(
        kind, sum(node.get("extras", {}).get("movara") == kind for node in doc["nodes"])
    )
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
