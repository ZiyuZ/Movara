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
import subprocess
import sys
from functools import cache, partial
from itertools import pairwise
from pathlib import Path
from urllib.request import Request, urlopen

import bpy
from mathutils import Vector

ROOT = Path(__file__).resolve().parents[1]
CACHE = ROOT / ".cache/xinjiekou"
CACHE.mkdir(parents=True, exist_ok=True)
sys.path.append(str(CACHE / "lib"))
sys.path.insert(0, str(ROOT / "scripts"))
import shapely as sh
from bake_sky_visibility import bake_sky_visibility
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


def xy(p):
    return p["x"], p["y"]


def footprint(surface):
    inside = list(map(xy, surface["inner_boundary"]))
    outside = list(map(xy, surface["outer_boundary"]))
    return sh.Polygon(inside + outside[::-1]).buffer(0)


def exclusions(view):
    occupied, corridors = [], []
    for surface in view["road_surfaces"]:
        occupied.append(footprint(surface))
        inside = list(map(xy, surface["inner_boundary"]))
        outside = list(map(xy, surface["outer_boundary"]))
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
    for island in view.get("corner_plantings", []):
        occupied.append(sh.Polygon(list(map(xy, island["perimeter"]))))
    for rail in view["guardrails"]:
        occupied.append(sh.LineString(list(map(xy, rail["points"]))).buffer(0.35))
    return sh.union_all(occupied, grid_size=0.001), sh.union_all(
        corridors, grid_size=0.001
    )


def sidewalk_index(view):
    return sh.STRtree(
        [
            sh.LineString(list(map(xy, s["outer_boundary"])))
            for s in view["road_surfaces"]
            if s["kind"] == "sidewalk" and not s["is_junction_lane"]
        ]
    )


def sidewalk_offset(index, origin, direction, reach):
    """Return the first outside edge along a perpendicular transect."""
    x, y = origin
    dx, dy = direction
    ray = sh.LineString([origin, (x + reach * dx, y + reach * dy)])
    return min(
        (
            ray.project(index.geometries[i].intersection(ray).centroid)
            for i in index.query(ray, predicate="intersects")
        ),
        default=None,
    )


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


view = network()
roads, clear = exclusions(view)
# Lane ribbons leave triangular gaps between adjacent turning paths.
# Pave the entire intersection up to the four kerbs, including those gaps.
square = min(
    view["junction_centers"], key=lambda k: math.hypot(*xy(view["junction_centers"][k]))
)
kerbs = [
    xy(p)
    for strip in view["road_surfaces"]
    if strip["kind"] == "sidewalk" and str(strip["junction_id"]) == square
    for p in strip["inner_boundary"]
]
square_pavement = sh.Polygon(sorted(kerbs, key=lambda p: math.atan2(p[1], p[0])))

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
    if channel == "Roughness":
        node.image.colorspace_settings.name = "Non-Color"
    bsdf = m.node_tree.nodes["Principled BSDF"]
    m.node_tree.links.new(node.outputs["Color"], bsdf.inputs[channel])


def curtain(name, frame, tint, band):
    m = material("Windows " + name, "ffffff", 0.23, 0.32, 0.84)
    img = Image.new("RGB", (512, 512), "#" + frame)
    # Bake finish into the same window atlas. The spandrels on Jinling
    # are painted masonry, those on the curtain towers are anodised panels.
    finish = Image.new("L", img.size, 186 if name == "Jinling" else 104)
    polish = ImageDraw.Draw(finish)
    office = random.Random(name)
    night = Image.new("RGB", img.size)
    d, glow = ImageDraw.Draw(img), ImageDraw.Draw(night)
    for y in range(0, 512, 64):
        for x in range(0, 512, 32):
            shade = rng.uniform(0.8, 1.13)
            glass = tuple(int(c * shade) for c in bytes.fromhex(tint))
            pane = (x + 1, y + band, x + 30, y + 60)
            gloss = round(47 + (shade - 1) * 49)
            polish.rectangle(pane, fill=gloss, outline=78)
            polish.line((x + 16, y + band, x + 16, y + 60), fill=97)
            polish.line((x + 1, y + 59, x + 30, y + 59), fill=86)
            # Reflected sky above a darker sill, partial sunshades and interior
            # partitions. The same shade cuts the emissive pass after dark.
            for row in range(y + band, y + 61):
                ratio = (row - y - band) / (61 - band)
                value = 1.07 - 0.27 * ratio + 0.07 * (ratio > 0.77)
                d.line(
                    (x + 1, row, x + 30, row),
                    fill=tuple(min(255, round(c * value)) for c in glass),
                )
            shade_depth = office.choice([0, 0, 0, 5, 9, 16, 23])
            if shade_depth:
                shade_color = tuple(round(c * 0.72 + 58) for c in glass)
                d.rectangle(
                    (x + 2, y + band, x + 29, y + band + shade_depth), fill=shade_color
                )
                for v in range(2, shade_depth, 3):
                    d.line((x + 2, y + band + v, x + 29, y + band + v), fill=glass)
            d.line(
                (x + 16, y + band, x + 16, y + 60),
                fill=tuple(int(c * 0.73) for c in glass),
            )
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
            if shade_depth:
                glow.rectangle(
                    (x + 2, y + band, x + 29, y + band + shade_depth), fill="#241f19"
                )
    map_texture(m, img, "Base Color")
    map_texture(m, night, "Emission Color")
    map_texture(m, finish, "Roughness")
    return m


silver = material("Aluminium", "c9ced0", 0.32, 0.78)
cream = material("Limestone", "ddd0bb")
white = material("Porcelain", "f3f2ed")
charcoal = material("Basalt", "343c47")
gold = material("Brass", "d3a167", 0.25, 0.81)
strip = material("Windows Lightline", "ffcf8a", 0.32, 0.05, 1.25)
lit = material("Windows Canopy", "ffebc1", 0.3, 0.1, 1.2)
jade = curtain("Jinling", "ecebe7", "31726d", 18)
sky = curtain("Sky", "8195a3", "6591ae", 6)
steel = curtain("Steel", "5a6a77", "465f74", 11)
aqua = curtain("Crystal", "a7bac2", "83a5b5", 3)
shops = curtain("Arcade", "928978", "505563", 8)
dark = material("Polished granite", "443532", 0.24, 0.025)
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
# Preserve the scan's variation while matching each surface finish.
# The 8-bit roughness scan varies by less than one level RMS. Expand
# its range and pick up the larger pores before lossy WebP encoding.
wall_grain = ImageChops.add(
    scan("concrete_wall_004", "Rough")
    .convert("L")
    .point(lambda x: 128 + (x - 197) * 14),
    scan("concrete_wall_004", "Diffuse")
    .convert("L")
    .point(lambda x: 128 + (119 - x) * 4),
    offset=-60,
)
pbr(cream, strength=0.29, roughness=wall_grain.point(lambda x: 114 + x * 0.33))
pbr(white, strength=0.12, roughness=wall_grain.point(lambda x: 54 + x * 0.24))
pbr(charcoal, strength=0.21, roughness=wall_grain.point(lambda x: 92 + x * 0.31))
pbr(lawn, "grass_ground", scan("grass_ground", "Diffuse"), 0.85)
pbr(
    dark,
    strength=0.13,
    roughness=wall_grain.point(lambda x: x * 0.25 + 12),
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
copper = np.clip(oxidation[..., None] * [29, 26, 18] + [103, 84, 66], 0, 255)
bloom = np.clip((-oxidation - 0.26) * 1.25, 0, 1)[..., None]
copper = copper * (1 - bloom) + bloom * [54, 92, 79]
bronze.node_tree.nodes["Principled BSDF"].inputs["Metallic"].default_value = 0.73
pbr(
    bronze,
    diff=Image.fromarray(copper.astype(np.uint8)),
    strength=0.19,
    roughness=Image.fromarray(np.clip(134 - oxidation * 55, 72, 185).astype(np.uint8)),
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
        glazed = m in (jade, sky, steel, aqua, shops)
        if tile is None:
            tile = (29, 25) if glazed else (4, 4)
        a = [(x, y, z) for x, y in path]
        b = [(x, y, top) for x, y in path]
        self.face(b, m)
        self.face(a[::-1], m)
        # The starting UV varies between towers but joins at each corner.
        start = (round(a[0][0] + 3 * a[0][1]) % 16) / 16 if glazed else 0
        for i in range(len(a)):
            u = math.dist(a[i - 1], a[i]) / tile[0]
            v = (top - z) / tile[1]
            self.face(
                [a[i - 1], a[i], b[i], b[i - 1]],
                m,
                [(start, 0), (start + u, 0), (start + u, v), (start, v)],
            )
            if glazed:
                start += u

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


hotel_site = (-85, 85, 16)
xinbai_site = (85, -85, 21)
central_site = (-85, -85, 25)
light_extent = 256


def corner(x, y, r):
    offset = 45.5 - r
    return x - math.copysign(offset, x), y - math.copysign(offset, y), math.atan2(-x, y)


def blocks():
    """Street-wall footprints, shared by the meshes and night lighting."""
    for sx in (-1, 1):
        for sy in (-1, 1):
            district = (sx + 1) + (sy + 1) // 2
            for i, (x, y, w, d) in enumerate([(45, 213, 30, 52), (213, 44, 52, 27)]):
                index = district + 2 * i
                yield sx * x, sy * y, w, d, 13 + 4 * (index % 3), index, False
            for i, (x, y, w, d) in enumerate(
                [(213, 88, 49, 55), (94, 213, 49, 51), (214, 214, 50, 50)]
            ):
                yield sx * x, sy * y, w, d, 17, district + i, True


def frontages(x, y, w, d):
    points = rect(x, y, w, d, 6)
    for (ax, ay), (bx, by) in pairwise(points + [points[0]]):
        length = math.hypot(by - ay, bx - ax)
        yield ax, ay, math.atan2(by - ay, bx - ax), length, round(length / 6.2)


def window_light(energy, x, y):
    # Only evaluate texels close to the facade. Each pool fades towards
    # the outer kerb and the opaque pillars between neighbouring windows.
    axis = x[0]
    for cx, cy, w, d, *_ in blocks():
        for ax, ay, yaw, length, count in frontages(cx, cy, w, d):
            u, v = cos(yaw), sin(yaw)
            for k in range(count):
                t = (k + 0.5) * length / count
                px, py = ax + t * u + v, ay + t * v - u
                i, j = axis.searchsorted([px - 9, px + 9])
                a, b = axis.searchsorted([-py - 9, -py + 9])
                dx = x[a:b, i:j] - px
                dy = y[a:b, i:j] - py
                energy[a:b, i:j] += 0.86 * np.exp(
                    -(((dx * u + dy * v) / 2.6) ** 2 + ((dy * u - dx * v) / 3.8) ** 2)
                )


def storefront_paving():
    """Bake the entrance pools once. All four paving meshes share world UVs."""
    axis = (np.arange(2048, dtype=np.float32) + 0.5) / 1024 - 1
    x, y = np.meshgrid(axis * light_extent, -axis * light_extent)
    energy = np.zeros_like(x)
    for site, count in [
        (central_site, 5),
        (xinbai_site, 5),
        (hotel_site, 3),
        ((85, 85, 16), 4),
    ]:
        cx, cy, a = corner(*site)
        r = site[2]
        for j in range(count):
            angle = a + ((j + 0.5) / count - 0.5) * pi / 2
            along = (x - cx) * sin(angle) - (y - cy) * cos(angle) - r
            across = (x - cx) * cos(angle) + (y - cy) * sin(angle)
            # A broad pool across the entrance and a narrower streak cast
            # through the glazed door. Anchor the spill at the same bay.
            anchor(
                "lamp",
                cx + (r + 1) * sin(angle),
                cy - (r + 1) * cos(angle),
                4.6,
                radius=15,
                yaw=angle,
                intensity=0.82,
                circuit="windows",
            )
            energy += np.exp(-((along / 8.8) ** 2 + (across / 4.3) ** 2))
            energy += 0.65 * np.exp(-((along / 10.8) ** 2 + (across / 1.22) ** 2))
            energy += 0.55 * np.exp(-((along / 2.4) ** 2 + (across / 2.3) ** 2))
    window_light(energy, x, y)
    # Station portals and transom light falling across the long galleries.
    for along, across in ((np.abs(x), np.abs(y)), (np.abs(y), np.abs(x))):
        gallery = (
            np.exp(-(((across - 38.5) / 4.8) ** 2))
            * np.clip((along - 53) / 9, 0, 1)
            * np.clip((134 - along) / 9, 0, 1)
        )
        energy += gallery * (0.7 + 0.14 * np.cos((along - 64) * math.tau / 7.4))
    energy += 1.65 * np.exp(
        -(((np.abs(x) - 31) / 3.6) ** 2 + ((np.abs(y) - 60) / 4.4) ** 2)
    )
    for sx in (-1, 1):
        for sy in (-1, 1):
            for j in range(9):
                t = 57 + 8 * j
                for px, py, yaw in [(38 * sx, t * sy, pi / 2), (t * sx, 38 * sy, 0)]:
                    anchor(
                        "lamp",
                        px,
                        py,
                        4,
                        radius=11,
                        yaw=yaw,
                        intensity=0.7,
                        circuit="windows",
                    )
            anchor(
                "lamp",
                31 * sx,
                65 * sy,
                3,
                radius=9,
                yaw=pi / 2,
                intensity=0.7,
                circuit="windows",
            )
    # Preserve the stone joints through the light wash.
    value = np.asarray(tiles)[
        (-y * 2048 / 6).astype(int) % 2048, (x * 2048 / 6).astype(int) % 2048, 0
    ]
    rgb = energy[..., None] ** 0.5 * (value[..., None] / 220) ** 0.6 * [126, 102, 78]
    ground = plaza.copy()
    ground.name = "Windows Paving"
    map_texture(
        ground, Image.fromarray(np.clip(rgb, 0, 255).astype(np.uint8)), "Emission Color"
    )
    nodes = ground.node_tree.nodes
    shader = nodes["Principled BSDF"]
    shader.inputs["Emission Strength"].default_value = 0.82
    image = shader.inputs["Emission Color"].links[0].from_node
    image.extension = "EXTEND"
    coords = nodes.new("ShaderNodeUVMap")
    coords.uv_map = "Illumination"
    ground.node_tree.links.new(coords.outputs["UV"], image.inputs["Vector"])
    return ground


def place_paving(batch):
    mesh = batch.mesh()
    uv = mesh.uv_layers.new(name="Illumination")
    uv.data.foreach_set(
        "uv",
        [
            k
            for x, y, _ in batch.points
            for k in (x / (2 * light_extent) + 0.5, y / (2 * light_extent) + 0.5)
        ],
    )
    place(mesh)


lit_paving = storefront_paving()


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
                .difference(square_pavement)
                .difference(blocked.buffer(0.04, quad_segs=2))
                .simplify(0.015)
            )
            for tri in sh.constrained_delaunay_triangles(polygon).geoms:
                stone.face(
                    [
                        (a, b, 0.11)
                        for a, b in list(sh.orient_polygons(tri).exterior.coords)[:3]
                    ],
                    lit_paving,
                )
    place_paving(stone)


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


def spray(batch, base, angle, span, width, lift, mat, *, petal=False):
    # Folded blade with a central vein and raised tips.
    x, y, z = base
    u, v = cos(angle), sin(angle)
    # A cupped bloom has a short rounded rim. Pointed blades curl down.
    last = [base] * 3
    for f, w in (
        [(0.55, 0.8), (0.87, 1.0), (1, 0.45)]
        if petal
        else [(0.44, 1.0), (0.84, 0.56), (1.0, 0)]
    ):
        section = []
        for k in (-1, 0, 1):
            lateral = k * width * w
            z1 = lift * f + width * (
                (-0.23 if petal else 0.32) * sin(f * pi)
                + (0.22 if petal else -0.25) * w * abs(k)
            )
            section.append(
                (
                    x + f * span * u - v * lateral,
                    y + f * span * v + u * lateral,
                    z + z1,
                )
            )
        for j in range(2):
            q = [last[j], section[j], section[j + 1], last[j + 1]]
            batch.face(list(dict.fromkeys(q)), mat)
        last = section


@cache
def leaf_surface():
    # Bake a tile of overlapping leaf pairs. The two sides of each folded
    # blade differ slightly in value and meet at a raised midrib.
    rand = random.Random(727)
    size = 1024
    shade = Image.new("L", (size, size), 76)
    relief = Image.new("L", shade.size, 0)
    paint, depth = ImageDraw.Draw(shade), ImageDraw.Draw(relief)
    for _ in range(27000):
        x, y = rand.randrange(size), rand.randrange(size)
        angle = rand.random() * 2 * pi
        a = rand.uniform(5, 14)
        b = a * rand.uniform(0.3, 0.58)
        u, v = cos(angle), sin(angle)
        light = rand.randint(136, 238)
        for dx in [0, size if x < 15 else -size] if x < 15 or x >= size - 15 else [0]:
            for dy in (
                [0, size if y < 15 else -size] if y < 15 or y >= size - 15 else [0]
            ):

                def point(t, w, x=x + dx, y=y + dy, a=a, b=b, u=u, v=v):
                    return (
                        x + a * t * u - b * w * v,
                        y + a * t * v + b * w * u,
                    )

                for sign in (-1, 1):
                    side = [
                        point(-1, 0),
                        point(-0.55, 0.75 * sign),
                        point(0, sign),
                        point(0.58, 0.56 * sign),
                        point(1, 0),
                    ]
                    paint.polygon(side, light + sign * 15)
                    depth.polygon(side, 130 + sign * 15)
                depth.line([point(-0.8, 0), point(0.7, 0)], 183)
    dy, dx = np.gradient(np.asarray(relief, dtype=float) / 210)
    normals = np.stack([-dx, dy, np.ones_like(dx)], axis=2)
    normals /= np.linalg.norm(normals, axis=2, keepdims=True)
    path = CACHE / "Privet-normal.png"
    Image.fromarray(((normals + 1) * 127.5).astype(np.uint8)).save(path)
    normal = bpy.data.images.load(str(path))
    normal.colorspace_settings.name = "Non-Color"
    return shade.convert("RGB"), normal


def hedge_material(name, tint):
    shade, normal = leaf_surface()
    m = material(name, "ffffff", 0.86, 0)
    # Bake the tint into base colour so glTF viewers need no Blender mix node.
    map_texture(
        m,
        ImageChops.multiply(shade, Image.new("RGB", shade.size, "#" + tint)),
        "Base Color",
    )
    nodes = m.node_tree.nodes
    link = m.node_tree.links.new
    sample = nodes.new("ShaderNodeTexImage")
    sample.image = normal
    bump = nodes.new("ShaderNodeNormalMap")
    link(sample.outputs[0], bump.inputs["Color"])
    link(bump.outputs[0], nodes["Principled BSDF"].inputs["Normal"])
    return m


def channel_gardens():
    beds = [
        sh.Polygon(list(map(xy, area["planting"])))
        for area in view.get("corner_plantings", [])
        if str(area["junction_id"]) == square and area["planting"]
    ]
    if len(beds) != 8:
        raise ValueError(
            "Recompile the square with four channel islands and four cycle separators"
        )
    garden = random.Random(2410)
    palette = []
    for name, base, tip in [
        ("Loropetalum", "653948", "925564"),
        ("Golden privet", "8bad39", "b3ca50"),
        ("Red alternanthera", "ab383b", "d45345"),
        ("Boxwood", "4e7028", "799943"),
    ]:
        mat = hedge_material(name, base)
        shoots = Batch("Hedge shoots")
        colors = [
            material(name + " shade", base, 0.88, 0),
            material(name + " tips", tip, 0.83, 0),
        ]
        for i in range(26):
            a = i * 2.4
            r = 0.14 * math.sqrt(i / 26)
            spray(
                shoots,
                (r * cos(a), r * sin(a), -0.026),
                a + garden.uniform(-0.9, 0.9),
                0.054,
                0.021,
                garden.uniform(0.045, 0.095),
                garden.choice(colors),
            )
        if name == "Red alternanthera":
            # Raised clusters keep the red border legible at eye height.
            reds = [material("Salvia", c, 0.78) for c in ("bc3022", "ef4933", "96232a")]
            for j in range(4):
                angle = j * 2.4
                x, y = 0.073 * cos(angle), 0.073 * sin(angle)
                h = 0.088 + 0.042 * sin(j)
                shoots.rod((x, y, -0.035), (x, y, h), 0.004, colors[0], n=4)
                for k in range(6):
                    spray(
                        shoots,
                        (x, y, h - 0.044 + k * 0.01),
                        k * 2.4,
                        0.03,
                        0.012,
                        0.036,
                        reds[k % 3],
                        petal=True,
                    )
        palette.append((mat, shoots.mesh()))

    for bed in beds:
        outline = bed.buffer(-0.055).segmentize(0.16)
        sh.prepare(outline)
        x0, y0, x1, y1 = outline.bounds
        cx, cy = outline.centroid.coords[0]

        divider = bed.area < 65

        def band(x, y, cx=cx, cy=cy, divider=divider):
            if divider:
                return 3 if abs(x - cx) < 6 else 1
            u, v = abs(x) - abs(cx), abs(y) - abs(cy)
            # Dark clipped hedges near the two signal posts and a curved
            # flowering centre, as seen from the approaches.
            if abs(u - v) > 13 or (abs(u - v) > 7 and u + v > 0):
                return 0
            d = (u + v) * 0.707 + 0.85 * sin((u - v) * 0.32)
            return 0 if d > 1.45 else 1 if d > -0.7 else 2 if d > -2.2 else 3

        crown = Batch("Channel hedge")
        loop = list(outline.exterior.coords)
        points = {(x, y): 0.39 for x, y in loop}
        for j in range(math.ceil((y1 - y0) / 0.155)):
            for i in range(math.ceil((x1 - x0) / 0.155)):
                x = x0 + 0.155 * i + garden.uniform(-0.062, 0.062)
                y = y0 + 0.155 * j + garden.uniform(-0.062, 0.062)
                if not sh.contains_xy(outline, x, y):
                    continue
                edge = outline.exterior.distance(sh.Point(x, y))
                if edge < 0.055:
                    continue
                k = band(x, y)
                z = 0.39 + min(edge / 0.25, 1) ** 0.55 * (
                    (0.235, 0.17, 0.12, 0.15)[k]
                    + 0.023 * sin(4 * x + 2 * y)
                    + garden.uniform(-0.026, 0.026)
                )
                points[x, y] = z
                if edge > 0.16 and garden.random() < (0.48 if k == 2 else 0.22):
                    place(palette[k][1], x, y, garden.random() * 2 * pi).location.z = z
        # One irregular continuous crown instead of rows of separate shrubs.
        for tri in sh.delaunay_triangles(sh.MultiPoint(list(points))).geoms:
            if not outline.covers(tri.centroid):
                continue
            ring = list(sh.orient_polygons(tri).exterior.coords)[:3]
            k = band(*tri.centroid.coords[0])
            crown.face(
                [(x, y, points[x, y]) for x, y in ring],
                palette[k][0],
                [(x / 2, y / 2) for x, y in ring],
            )
        station = 0
        for (x, y), (u, v) in pairwise(loop):
            end = station + math.hypot(u - x, v - y) / 2
            crown.face(
                [(x, y, 0.16), (u, v, 0.16), (u, v, 0.39), (x, y, 0.39)],
                palette[band(x, y)][0],
                [(station, 0), (end, 0), (end, 0.115), (station, 0.115)],
            )
            station = end
        import bmesh

        data = crown.mesh()
        surface = bmesh.new()
        surface.from_mesh(data)
        bmesh.ops.remove_doubles(surface, verts=list(surface.verts), dist=0.0001)
        for face in surface.faces:
            face.smooth = face.normal.z > 0.2
        surface.to_mesh(data)
        surface.free()
        place(data)


def monument():
    # Keep the height of the plinth and bronze independent of the planting radius.
    scale = (9 / 17.35, 9 / 17.35, 1)
    b = Batch("Sun Yat-sen • 1912")
    for r, z, t, m in [
        (17.29, 0.135, 0.18, cream),
        (11.75, 0.18, 0.66, plaza),
        (8.42, 0.66, 0.78, cream),
        (8.06, 0.78, 0.81, lawn),
        (6.3, 0.81, 0.84, cream),
        (5.1, 0.84, 0.94, cream),
    ]:
        b.rod((0, 0, z), (0, 0, t), r, m, n=96)

    # The south stair opens onto a continuous walk around the inner flower bed.
    # Leave a 30 degree gap in the outside planting, including its soil and kerbs.
    def sector(start, end, inside, outside):
        angles = [start + (end - start) * k / 5 for k in range(6)]
        return [(outside * cos(t), outside * sin(t)) for t in angles] + [
            (inside * cos(t), inside * sin(t)) for t in reversed(angles)
        ]

    pavers = [
        pbr(material("Walk granite " + tone, tone, 0.78), strength=0.21)
        for tone in ["c5b49e", "cebea6", "c9baa3"]
    ]
    for i in range(48):
        a = i * pi / 24
        for j in range(3):
            r = 8.4 + j * 1.12
            b.slab(
                sector(a + 0.0009, a + pi / 24 - 0.0009, r, r + 1.105),
                0.659,
                0.68,
                pavers[(i * i + j * 5 + i * j) % len(pavers)],
            )
        if i in range(34, 38):
            continue
        for r, outer, h, mat in [
            (11.73, 12.25, 0.77, cream),
            (12.25, 16.68, 0.56, lawn),
            (16.68, 17.25, 0.56, cream),
        ]:
            b.slab(sector(a, a + pi / 24, r, outer), 0.18, h, mat)
    # Keep both flower rings instanced independently of the access opening.
    blossom = Batch("Parterre")
    inner_flowers = Batch("Parterre inner")
    foliage = hedge_material("Boxwood", "557334")
    blooms = [
        [material("Carmine", "b61e39"), material("Coral", "ee4853")],
        [material("Ochre", "ee881b"), material("Buttercup", "ffd65a")],
    ]
    greens = [material("Laurel", "4f712f"), material("Spring tips", "849949"), foliage]
    garden = random.Random(8432)

    # Ground colour survives the petal LOD transition. Stamp the same
    # planting positions in radial coordinates onto the substrate.
    bedmaps = [Image.new("RGB", (1024, 512), "#394723") for _ in range(3)]
    beds = [material("Planted bed " + str(i), "ffffff", 0.91, 0) for i in range(3)]
    for row, (r, width, h, n) in enumerate(
        [(14.7, 1.12, 0.64, 25), (13.3, 1.22, 0.62, 23), (7.4, 0.8, 0.84, 13)]
    ):
        petals = inner_flowers if row == 2 else blossom
        for i in range(n):
            for j in range(7):
                a = 0.009 + (i + garden.random()) * (pi / 12 - 0.018) / n
                radius = r + width * ((j + garden.random()) / 7 - 0.5)
                x, y = radius * cos(a), radius * sin(a)
                z = h + garden.uniform(0.034, 0.106)
                for k in range(4):
                    spray(
                        petals,
                        (x, y, h),
                        k * pi / 2 + a + garden.random(),
                        0.104,
                        0.037,
                        (z - h) * 0.75,
                        garden.choice(greens),
                    )
                petals.rod((x, y, h), (x, y, z), 0.005, foliage, n=4)
                u = (a - 0.014) / (pi / 12 - 0.028) * 1024
                v = (0.5 - (radius - r) / width) * 512
                radius = garden.uniform(0.051, 0.085)
                du = radius * 1024 / (r * (pi / 12 - 0.028))
                dv = radius * 512 / width
                d = ImageDraw.Draw(bedmaps[row])
                d.ellipse(
                    (u - du * 1.35, v - dv * 1.35, u + du * 1.35, v + dv * 1.35),
                    fill="#57632c",
                )
                d.ellipse(
                    (u - du, v - dv, u + du, v + dv),
                    fill="#bd8a27" if row == 1 else "#842734",
                )
                hue = garden.choice(blooms[row % 2])
                for k in range(6):
                    spray(
                        petals,
                        (x, y, z),
                        k * pi / 3 + a,
                        radius,
                        radius * 0.51,
                        garden.uniform(0.014, 0.03),
                        hue,
                        petal=True,
                    )
                petals.rod(
                    (x, y, z), (x, y, z + 0.023), radius * 0.25, blooms[1][1], n=5
                )
    for bed, tex in zip(beds, bedmaps, strict=True):
        map_texture(bed, tex, "Base Color")
    # Low groundcover behind the kerb keeps the edging distinct from the flowers.
    verge = Batch("Hedge shoots")
    for _ in range(750):
        a = garden.uniform(0.01, pi / 12 - 0.01)
        r = garden.uniform(15.35, 16.59)
        spray(
            verge,
            (r * cos(a), r * sin(a), 0.55),
            garden.uniform(0, 2 * pi),
            0.095,
            0.044,
            garden.uniform(0.055, 0.14),
            garden.choice(greens),
        )
    turf = verge.mesh()
    flowers = blossom.mesh()
    inner = inner_flowers.mesh()
    for i in range(24):
        a = i * pi / 12
        place(inner, angle=a, scale=scale)
        opening = i in (17, 18)
        if not opening:
            place(flowers, angle=a, scale=scale)
            place(turf, angle=a, scale=scale)
        for r, w, h, m in [
            (14.7, 1.16, 0.64, beds[0]),
            (13.3, 1.32, 0.62, beds[1]),
            (7.4, 0.85, 0.84, beds[2]),
        ]:
            if opening and r > 12:
                continue
            steps = [a + 0.014 + t * (pi / 12 - 0.028) / 6 for t in range(7)]
            path = [((r + w / 2) * cos(t), (r + w / 2) * sin(t)) for t in steps]
            path += [((r - w / 2) * cos(t), (r - w / 2) * sin(t)) for t in steps[::-1]]
            # Keep a continuous soil strip at the edge.
            b.slab(path, 0.5, h - 0.002, foliage)
            for k in range(6):
                b.face(
                    [(*path[j], h) for j in (k, k + 1, -2 - k, -1 - k)],
                    m,
                    [(k / 6, 1), ((k + 1) / 6, 1), ((k + 1) / 6, 0), (k / 6, 0)],
                )
        if i % 2 == 0 and not opening:
            x, y = 15.94 * cos(a), 15.94 * sin(a)
            b.rod((x, y, 0.45), (x, y, 1.12), 0.12, charcoal)
            b.rod((x, y, 1.12), (x, y, 1.37), 0.12, lamp)
            anchor(
                "lamp",
                x * scale[0],
                y * scale[1],
                1.24,
                radius=3.6,
                yaw=a,
                intensity=0.68,
            )
            b.rod((x, y, 1.37), (x, y, 1.42), 0.15, dark)
    place(b.mesh(), scale=scale)
    # Twin optics in the outer bed, outside the circular walk. Each beam
    # affects only its receiver material, never the traffic lanes or drivers.
    b = Batch("Recessed monument floodlights")
    sculpture, pedestal = [], []
    for x, y, key in [
        (-3.7, -5.65, 1.0),
        (3.7, -5.65, 0.58),
        (-3.7, 5.65, 0.68),
        (3.7, 5.65, 0.82),
    ]:
        b.rod((x, y, 0.48), (x, y, 1.04), 0.058, charcoal)
        for side, beams, target, spread, power in [
            (-1, sculpture, 9.25, 19, 3.6),
            (1, pedestal, 3.2, 34, 0.29),
        ]:
            u, v = x + side * 0.116, y
            dz = target - 1.04
            distance = math.sqrt(u * u + v * v + dz * dz)

            def point(t, u=u, v=v, dz=dz, distance=distance):
                return (
                    u - u * t / distance,
                    v - v * t / distance,
                    1.04 + dz * t / distance,
                )

            b.rod(point(-0.14), point(0.16), 0.102, charcoal, n=12)
            b.rod(point(0.16), point(0.166), 0.082, lamp, n=12)
            # glTF Y-up source position, aim height, cone falloff and gain.
            beams.extend(
                [
                    u,
                    1.04,
                    -v,
                    target,
                    cos(math.radians(spread)),
                    cos(math.radians(spread * 0.40)),
                    power * key,
                ]
            )
    place(b.mesh())
    # Stepped pale granite pier with a projecting vertical inscription panel.
    b = Batch("Memorial steps")
    stone = pbr(material("Memorial granite", "d1c2ac", 0.68), strength=0.26)
    # Faint mineral grain and darker wet joints in the pale granite.
    grain = noise.normal(0, 0.24, (1024, 1024))
    flecks = np.clip((abs(grain) - 0.52) * 4, 0, 1)
    tint = 1.0 + grain * 0.13 - flecks * 0.11
    map_texture(
        stone,
        Image.fromarray(
            np.clip(tint[..., None] * [241, 238, 229], 0, 255).astype(np.uint8)
        ),
        "Base Color",
    )
    # Five shallow granite treads and two flared cheek walls, built in metres.
    for i in range(5):
        distance = 8.46 - i * 0.49
        z = 0.28 + i * 0.10
        width = 2 * (distance - 0.49) * math.tan(pi / 12)
        b.box(0, -distance + 0.26, 0.17, width, 0.52, z - 0.17, stone)
        b.box(0, -distance + 0.036, z - 0.012, width, 0.048, 0.016, plaza)
        for side in (-1, 1):
            b.box(
                side * (width / 2 + 0.08),
                -distance + 0.26,
                0.17,
                0.24,
                0.52,
                z + 0.01,
                stone,
            )
    b.slab(
        [(-1.60, -6.03), (1.60, -6.03), (1.46, -5.69), (-1.46, -5.69)],
        0.18,
        0.679,
        stone,
    )
    for z, w, h, m in [
        (0.94, 4.6, 0.19, stone),
        (1.13, 4.2, 0.18, stone),
        (1.31, 3.75, 0.16, stone),
        (1.47, 3.35, 3.36, stone),
        (4.83, 2.96, 0.21, stone),
        (5.04, 2.58, 0.18, stone),
        (5.22, 2.32, 0.15, patina),
    ]:
        b.box(0, 0, z, w, w, h, m, 0.035)
    for z in (2.31, 3.15, 3.99):
        b.box(0, 0, z, 3.354, 3.354, 0.012, roof, 0.035)
    b.box(0, -1.7, 1.47, 2.22, 0.17, 3.36, stone, 0.025)
    stone["movaraUplights"] = pedestal
    finish(b, bevel=0.016)
    b = Batch("Dedication")
    img = Image.new("RGB", (512, 1024), "#d1c2ac")
    pen = ImageDraw.Draw(img)
    for i, char in enumerate("孫中山先生"):
        pen.text(
            (256, 167 + i * 143),
            char,
            font=ImageFont.truetype(ARGS.font, 102),
            fill="#865219",
            anchor="mm",
        )
    pen.text(
        (256, 865),
        "1866 – 1925",
        font=ImageFont.truetype(ARGS.font, 40),
        fill="#865219",
        anchor="mm",
    )
    label = material("Inscription", "ffffff", 0.68)
    label["movaraUplights"] = pedestal
    map_texture(label, img, "Base Color")
    b.face(
        [
            (x, -1.789, z)
            for x, z in [(-0.78, 1.59), (0.78, 1.59), (0.78, 4.71), (-0.78, 4.71)]
        ],
        label,
        [(0, 0), (1, 0), (1, 1), (0, 1)],
    )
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
                    (7.25, 0.45, 0.315, 0.347),
                    (7.87, 0, 0.371, 0.413),
                    (8.08, 0, 0.342, 0.389),
                ]
            ]
        )
    profile(
        [
            (7.74, 0.04, 0.68, 0.48),
            (7.81, 0.04, 0.69, 0.48),
            (7.98, 0.035, 0.694, 0.488),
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
    # Fill the collar behind the lapels, including the gap below the chin.
    profile(
        [
            (9.21, -0.26, 0.23, 0.25),
            (9.50, -0.24, 0.36, 0.29),
            (9.84, -0.18, 0.33, 0.27),
            (9.98, -0.11, 0.26, 0.23),
        ]
    )
    # Open double-breasted overcoat. Both hems flare around the leading knee.
    previous = None
    for z, w, d, gap in [
        (6.73, 1.02, 0.71, 0.66),
        (6.76, 1.02, 0.71, 0.66),
        (7.22, 0.95, 0.68, 0.62),
        (7.98, 0.82, 0.625, 0.52),
        (8.55, 0.81, 0.60, 0.48),
        (9.24, 0.90, 0.603, 0.53),
        (9.58, 0.92, 0.57, 0.54),
        (9.76, 0.74, 0.48, 0.45),
        (9.92, 0.40, 0.38, 0.21),
    ]:
        row = []
        for i in range(65):
            a = gap + (math.tau - 2 * gap) * i / 64
            ripple = 0.023 * cos(17 * a + z) * min(1, 9.92 - z)
            row.append(
                (
                    (w + ripple) * sin(a),
                    -(d + ripple) * cos(a) - 0.08 * sin(a) * max(0, 8 - z),
                    z + 0.052 * sin(a) * max(0, 8 - z),
                )
            )
        if previous:
            for i in range(64):
                b.face([previous[i], previous[i + 1], row[i + 1], row[i]], bronze)
        previous = row
    for z in (8.22, 8.45, 8.68, 8.91, 9.14):
        b.orb(0, -0.531, z, 0.036, 0.031, 0.036, patina)
    for side in [-1, 1]:
        reach = 0.84 if side < 0 else 0.29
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

    # Relief on the same continuous facial surface as the brow, cheeks and jaw.
    def face(x, z):
        def bump(cx, cz, w, d):
            return math.exp(-(((abs(x) - cx) / w) ** 2) - ((z - cz) / d) ** 2)

        return (
            0.023 * bump(0.35, 10.565, 0.195, 0.042)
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
        b.orb(s * 0.131, -0.387, 10.554, 0.071, 0.019, 0.014, patina, 12)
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

    def seam(path, r, m=bronze):
        for a, bp in pairwise(path):
            b.rod(a, bp, r, m, n=8)

    # Notched lapels over a vest and tie, as in the Xinjiekou unveiling photos.
    def panel(points, m):
        b.face(points, m)
        seam(points + [points[0]], 0.012, m)

    panel(
        [
            (-0.078, -0.46, 9.87),
            (0.078, -0.46, 9.87),
            (0.045, -0.492, 9.72),
            (0.092, -0.56, 9.29),
            (0, -0.56, 9.16),
            (-0.092, -0.56, 9.29),
            (-0.045, -0.492, 9.72),
        ],
        patina,
    )
    for side in [-1, 1]:

        def lapel(points, side=side):
            panel([(side * x, y, z) for x, y, z in points], bronze)

        lapel(
            [
                (0.22, -0.34, 9.97),
                (0.62, -0.39, 9.67),
                (0.42, -0.53, 9.58),
                (0.64, -0.46, 9.55),
                (0.37, -0.603, 8.87),
                (0.28, -0.56, 8.67),
                (0.33, -0.59, 9.39),
            ]
        )
        lapel(
            [
                (0.22, -0.34, 9.97),
                (0.32, -0.56, 9.44),
                (0.025, -0.556, 9.05),
                (0.15, -0.52, 9.55),
            ]
        )
        for z in (8.15, 8.54, 8.93):
            b.orb(side * 0.49, -0.49, z, 0.052, 0.045, 0.052, patina)
        for j in range(4):
            reach = 0.84 if side < 0 else 0.29
            b.orb(
                side * 0.847,
                -reach - 0.16 + j * 0.072,
                7.715 - 0.019 * j,
                0.099,
                0.052,
                0.095,
                bronze,
                12,
            )
        # Eyelids, cheek folds and parted combed hair.
        for j in [-1, 1]:
            seam(
                [
                    (side * u, -0.411 + 0.21 * u * u, 10.555 + j * v)
                    for u, v in [
                        (0.061, 0.0),
                        (0.11, 0.018),
                        (0.15, 0.023),
                        (0.197, 0.012),
                        (0.229, 0),
                    ]
                ],
                0.009,
            )
        seam(
            [
                (side * u, -0.423 + 0.34 * u * u, z)
                for u, z in [
                    (0.072, 10.608),
                    (0.126, 10.63),
                    (0.19, 10.64),
                    (0.253, 10.615),
                ]
            ],
            0.021,
            patina,
        )
        seam(
            [
                (side * 0.027, -0.416, 10.306),
                (side * 0.078, -0.403, 10.305),
                (side * 0.128, -0.39, 10.296),
            ],
            0.009,
            patina,
        )

    # Fit the head to the collar and preserve the long coat. Keep the base and crown fixed.
    def tailor(x, y, z):
        if z > 10.07:
            return x * 0.88, y * 0.90, 9.96 + 0.88 * (z - 10.07)
        return x, y, z

    b.points = [tailor(*p) for p in b.points]
    obj = finish(b, subdivide=True)
    # Patinated cast folds stay flush with the coat and trousers.
    for vertex in obj.data.vertices:
        x, y, z = vertex.co
        if 7.58 < z < 9.69 and abs(x) < 0.69 and y < -0.14:
            a = abs(x)
            waist = math.exp(-(((z - 8.33) / 0.31) ** 2))
            drape = math.exp(-(((z - 7.74) / 0.58) ** 2))
            fold = 0.014 * waist * sin(32 * z - 14 * a) + 0.009 * drape * sin(
                24 * x + 2 * z
            )
            vertex.co.y += fold * min(1, a * 6) * min(1, (0.69 - a) * 10)
        elif 5.85 < z < 7.47 and y < 0.03:
            vertex.co.y += (
                0.026 * math.exp(-(((z - 6.72) / 0.32) ** 2)) * sin(26 * z + 6 * x)
            )
        elif z > 10.69 and y < 0.2:
            vertex.co.y += 0.009 * sin(93 * x - 16 * z) * min(1, (z - 10.69) * 6)
    low, high = [fn(v.co.z for v in obj.data.vertices) for fn in (min, max)]
    for v in obj.data.vertices:
        v.co.z = 5.37 + (v.co.z - low) * 5.75 / (high - low)

    # The same alloys are used in storefronts. Keep the beam receivers local.
    for i, original in enumerate(obj.data.materials):
        receiver = original.copy()
        receiver.name = "Monument " + original.name
        receiver["movaraUplights"] = sculpture
        obj.data.materials[i] = receiver
    # Bake both representations from the final sculpt, including its UVs.
    coarse = place(obj.data.copy())
    coarse.name = "Monument street silhouette"
    mod = coarse.modifiers.new("Distant silhouette", "DECIMATE")
    mod.ratio = min(1.0, 16500 / sum(len(f.vertices) - 2 for f in obj.data.polygons))
    bpy.context.view_layer.objects.active = coarse
    bpy.ops.object.modifier_apply(modifier=mod.name)
    for mesh, level in [(obj, "fine"), (coarse, "base")]:
        mesh["movaraLod"] = {"group": "monument", "level": level, "feature": 0.09}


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
    spacing = 3.8 if top > 120 else 4.2
    floors = round((crown - base) / spacing)
    b.slab(
        rect(x, y, w, d, cut, steps), base, crown, m, (29, 8 * (crown - base) / floors)
    )
    for j in range(1, floors):
        level = base + (crown - base) * j / floors
        sill = silver
        if name == "Xinbai":
            sill = lavender if j % 5 else opal
        elif name == "Deji II" and j % 8 == 0:
            sill = opal
        b.box(x, y, level, w + 0.42, d + 0.42, 0.19, sill, cut, steps)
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


# Original display artwork. Each screen has a single continuous UV field,
# so its artwork wraps the corner without restarting at every glazing bay.
@cache
def media_wall(name, warm):
    w, h = 1536, 704
    yy, xx = np.mgrid[:h, :w]
    x, y = xx / w, yy / h
    palette = (
        ["261646", "702065", "e45345", "ffb454", "fff2bd"]
        if warm
        else ["0d2438", "145b71", "20989a", "abd8cf", "fff3d5"]
    )
    cols = np.array([list(bytes.fromhex(c)) for c in palette])

    def gradient(t):
        return np.stack(
            [np.interp(t, np.linspace(0, 1, len(c)), c) for c in cols.T], -1
        )

    field = gradient(0.34 + 0.53 * y + 0.15 * x)
    if warm:
        # Layered silk folds, with fine gold threads following the weave.
        for i in range(6):
            v = y - (
                0.34
                + i * 0.122
                + 0.31 * np.sin(x * 5 + i * 0.41)
                + 0.08 * np.cos(x * 9 - i * 0.25)
            )
            t = 0.14 + 0.7 * np.exp(-v.clip(0) * 6) + 0.095 * np.cos(x * 12 + i)
            field = np.where((v > 0)[:, :, None], gradient(t), field)
            field[(v > 0.009) & (v < 0.012)] = cols[-1]
    else:
        # Misty mountain silhouettes, reflected in the river.
        field[((x - 0.65) * w) ** 2 + ((y - 0.36) * h) ** 2 < 88**2] = [255, 220, 155]
        for i in range(7):
            ridge = (
                0.46
                + i * 0.064
                + 0.09 * np.sin(x * 7 + i)
                + 0.03 * np.cos(x * 22 + i * 3)
                + 0.014 * np.sin(x * 57 + i)
            )
            field = np.where(
                (y > ridge)[:, :, None],
                gradient(0.66 - 0.092 * i + (y - ridge) * 0.64),
                field,
            )
        water = int(h * 0.82)
        rows = np.arange(water, h)
        reflected = (2 * water - rows + 6 * np.sin(rows * 0.55)).astype(int)
        field[water:] = field[reflected] * 0.84 + 22
    img = Image.fromarray(field.astype("uint8"))
    draw = ImageDraw.Draw(img)
    font = ImageFont.truetype(ARGS.font, 126)
    draw.text(
        (w * 0.38, h * 0.43),
        "锦  绣  金  陵" if warm else "山  水  城  林",
        anchor="mm",
        font=font,
        fill="#fff9e7",
    )
    draw.text(
        (w * 0.38, h * 0.60),
        "N   A   N   J   I   N   G",
        anchor="mm",
        font=ImageFont.truetype(ARGS.font, 38),
        fill="#fff9e7",
    )
    mat = material("Windows " + name, "ffffff", 0.42, 0.03, 1.55)
    for channel in ("Base Color", "Emission Color"):
        map_texture(mat, img, channel)
    return mat


def lettering(batch, text, x, y, z, angle, radius, size, step, mat):
    """Raised glyphs on a drum, or on a flat lintel when radius is zero."""
    font = bpy.data.fonts.load(ARGS.font, check_existing=True)
    for i, char in enumerate(text):
        if char == " ":
            continue
        dx = (i - (len(text) - 1) / 2) * step
        a = angle + (dx / radius if radius else 0)
        u = 0 if radius else dx
        curve = bpy.data.curves.new("Inscription", "FONT")
        curve.body = char
        curve.font = font
        curve.size = size
        curve.align_x = "CENTER"
        curve.align_y = "CENTER"
        curve.extrude = 0.052
        curve.resolution_u = 4
        ob = bpy.data.objects.new("Glyph", curve)
        bpy.context.collection.objects.link(ob)
        # Bake into the owning building to avoid a draw call per letter.
        mesh = ob.to_mesh()
        for f in mesh.polygons:
            points = []
            for k in f.vertices:
                px, py, pz = mesh.vertices[k].co
                points.append(
                    (
                        x + (px + u) * cos(a) + (radius + pz) * sin(a),
                        y + (px + u) * sin(a) - (radius + pz) * cos(a),
                        z + py,
                    )
                )
            batch.face(points, mat)
        ob.to_mesh_clear()
        bpy.data.objects.remove(ob, do_unlink=True)
        bpy.data.curves.remove(curve)


opal = material("Windows Opal", "fff1d7", 0.25, 0.2, 1.65)
ruby = material("Windows Scarlet", "e02524", 0.26, 0.22, 2.6)
smoke = material("Smoked blue mirror", "364956", 0.18, 0.53)
alabaster = material("Windows Fritted glass", "bbcbd1", 0.32, 0.34, 0.34)
lavender = material("Windows Ribbon", "bcb8f5", 0.32, 0.26, 1.4)
teal = material("Windows Atrium", "174447", 0.22, 0.32, 0.29)


def display_material(name, file, strength):
    mat = material("Windows " + name, "ffffff", 0.44, 0, strength)
    nodes = mat.node_tree.nodes
    node = nodes.new("ShaderNodeTexImage")
    node.image = bpy.data.images.load(str(ROOT / "scripts/assets" / file))
    for channel in ("Base Color", "Emission Color"):
        mat.node_tree.links.new(
            node.outputs["Color"], nodes["Principled BSDF"].inputs[channel]
        )
    return mat


retail = display_material("Central retail", "central-retail.jpg", 0.76)
interiors = display_material("Street interiors", "street-interiors.jpg", 0.62)


def arcade(b, polar, r, build):
    """Measure each curved shopfront in metres along the street-facing quadrant."""

    def p(s, depth, z):
        return polar(s / r, depth, z)

    def arc(s, w, d, z, h, m, uv=None):
        n = max(1, math.ceil(w / 1.1))
        for i in range(n):
            u, v = i / n, (i + 1) / n
            l, q = s + (u - 0.5) * w, s + (v - 0.5) * w
            tex = None
            if uv:
                x, y, dx, dy = uv
                tex = [
                    (x + t * dx, y + k * dy)
                    for t, k in [(u, 0), (v, 0), (v, 1), (u, 1)]
                ]
            b.face([p(l, d, z), p(q, d, z), p(q, d, z + h), p(l, d, z + h)], m, tex)

    def shelf(s, w, d0, d1, z, h, m):
        n = math.ceil(w / 1.1)
        for k in range(n):
            l = s - w / 2 + k * w / n
            q = l + w / n
            b.slab(
                [p(t, d, 0)[:2] for t, d in [(l, d1), (q, d1), (q, d0), (l, d0)]],
                z,
                z + h,
                m,
            )

    build(b, p, arc, shelf, pi * r / 2)


def central_arcade(b, p, arc, shelf, width):
    bay = width / 5
    shelf(0, width, -5.75, 0, 0.158, 0.024, dark)
    shelf(0, width, -5.75, 0.15, 5.56, 0.14, bronze)
    for j in range(-1, 2):
        # Keep the escalators on the central axis. The wings show display shelving.
        arc(
            j * width / 3,
            width / 3,
            -5.58,
            0.18,
            5.4,
            retail,
            (0.008, 0.586, 0.984, 0.405)
            if not j
            else (0.008 if j < 0 else 0.58, 0.56, 0.41, 0.34),
        )
    for j in range(-2, 3):
        s = j * bay
        shelf(s, bay, -2.2, 0.03, 0.182, 0.028, charcoal)
        for offset in (-2.9, 2.9):
            b.rod(
                p(s + offset, -3.5, 0.18), p(s + offset, -3.5, 5.56), 0.25, cream, n=12
            )
            b.rod(
                p(s + offset, -3.5, 0.19), p(s + offset, -3.5, 0.43), 0.26, gold, n=12
            )
            # Glazed retail display cases, with spotlit bottles on a raised counter.
            t = s + offset
            shelf(t, 1.52, -2.57, -1.93, 0.19, 0.76, bronze)
            shelf(t, 1.55, -2.6, -1.90, 0.95, 0.045, lit)
            for k in range(-3, 4):
                a = t + k * 0.166
                z = 1.15 + (0.07 * ((k + j) % 3))
                b.rod(
                    p(a, -2.2, 1), p(a, -2.2, z), 0.065, [gold, opal, teal][k % 3], n=6
                )
                b.rod(p(a, -2.2, z), p(a, -2.2, z + 0.045), 0.038, bronze, n=6)
        for k in range(-3, 4):
            t = s + k * bay / 7
            for d in (-4.15, -1.8):
                b.rod(p(t, d, 5.56), p(t, d, 5.495), 0.089, lit, n=8)
        # Sliding glass doors, thresholds and safety bands.
        arc(s, bay, -0.49, 0.2, 5.36, glass)
        for k in range(-3, 4):
            t = s + k * bay / 6
            shelf(t, 0.066, -0.58, -0.408, 0.20, 5.36, bronze)
        for z, h, m in (
            (0.21, 0.16, bronze),
            (1.38, 0.055, gold),
            (1.48, 0.021, white),
            (3.52, 0.34, bronze),
            (3.87, 0.055, opal),
        ):
            arc(s, bay, -0.39, z, h, m)
        for t in (-0.12, 0.12):
            b.rod(p(s + t, -0.31, 0.84), p(s + t, -0.31, 2.13), 0.032, gold)
            for z in (0.92, 2.05):
                b.rod(p(s + t, -0.31, z), p(s + t, -0.49, z), 0.029, gold)
        shelf(s, 2.82, -0.39, 0.58, 0.16, 0.043, silver)
        for k in (-1, 1):
            b.rod(
                p(s + 1.64 * k, 0.76, 0.16),
                p(s + 1.64 * k, 0.76, 0.91),
                0.086,
                silver,
                n=12,
            )
            b.rod(
                p(s + 1.64 * k, 0.76, 0.77),
                p(s + 1.64 * k, 0.76, 0.83),
                0.09,
                gold,
                n=12,
            )
    # Recessed kick lights behind the door thresholds.
    for j in range(-2, 3):
        shelf(j * bay, bay - 2.8, -0.39, -0.35, 0.29, 0.036, opal)
    # The four lightboxes separate the entrances. Their sides remain visible at grazing angles.
    for i in range(4):
        s = (i - 1.5) * bay
        shelf(s, 2.72, -0.68, 0.14, 0.16, 5.53, charcoal)
        arc(s, 2.53, 0.16, 0.41, 5.04, retail, (i * 0.25 + 0.004, 0.008, 0.242, 0.482))
        for t in (-1.34, 1.34):
            b.rod(p(s + t, 0.17, 0.19), p(s + t, 0.17, 5.54), 0.046, gold)
    # Transom glazing above the canopy and pale fritted curtain wall behind the screen.
    arc(0, width, 0.07, 5.67, 5.92, smoke)
    for i in range(32):
        t = (i - 15.5) * width / 32
        arc(
            t,
            width / 32 - 0.046,
            0.105,
            6,
            5.55,
            (steel, smoke, teal, smoke)[i % 4],
            (0.14, 0.12, 0.12, 0.39),
        )
        shelf(t, 0.063, 0.11, 0.24, 5.69, 5.86, silver)
    for z in (6.22, 8.17, 10.75):
        arc(0, width, 0.26, z, 0.085, silver)

    # Five fan-shaped fabric awnings. Alternating gores share their rib vertices.
    canvas = material("Cobalt canvas", "2455a0", 0.84, 0)
    ivory = material("Ivory canvas", "f9f6ec", 0.84, 0)
    for j in range(-2, 3):
        t = j * bay
        peak = p(t, 0.19, 7.64)

        def hem(f, t=t):
            return p(
                t + (f - 0.5) * bay,
                0.24 + 3.88 * sin(pi * f) ** 0.62,
                5.38 + 0.35 * abs(2 * f - 1),
            )

        for i in range(16):
            l, q = hem(i / 16), hem((i + 1) / 16)
            mid = hem((i + 0.5) / 16)
            mid = (*mid[:2], mid[2] - 0.084)
            m = canvas if i % 2 else ivory
            b.rod(peak, l, 0.024, silver, n=5)
            for v, w in ((l, mid), (mid, q)):
                b.face([peak, v, w], m)
                b.face([(*v[:2], v[2] - 0.16), (*w[:2], w[2] - 0.16), w, v], m)
            if i % 4 == 0:
                b.rod(p(t + (i / 16 - 0.5) * bay, -0.05, 5.25), l, 0.036, bronze, n=6)
        b.rod(p(t, 0.21, 7.5), p(t, 0.21, 7.98), 0.066, gold, n=10)


def street_entrance(b, p, arc, shelf, width, *, hotel):
    # Recess the rear image behind real columns, display plinths and glass.
    bay = width / 5
    metal = gold if hotel else silver
    wall = bronze if hotel else charcoal
    shelf(0, width, -5.74, 0.1, 0.16, 0.04, dark)
    shelf(0, width, -5.74, 0.1, 5.55, 0.17, wall)
    arc(0, width, 0.02, 5.7, 3, smoke)
    arc(
        0,
        3 * bay,
        -5.49,
        0.2,
        5.36,
        interiors,
        (0.005, 0.674 if hotel else 0.357, 0.99, 0.319 if hotel else 0.305),
    )
    for i in range(-2, 3):
        s = i * bay
        for k in (-1, 1):
            t = s + k * bay * 0.48
            shelf(t, 0.14, -0.38, 0.04, 0.2, 5.5, metal)
            shelf(t, 0.075, 0.04, 0.055, 0.36, 5.1, strip)
            for d in (-1.1, -3.2):
                b.rod(
                    p(s + k * bay * 0.26, d, 5.46),
                    p(s + k * bay * 0.26, d, 5.56),
                    0.128,
                    lit,
                    n=10,
                )
        if abs(i) == 2:
            uv = (0.005, 0.01, 0.49, 0.315) if i < 0 else (0.505, 0.01, 0.49, 0.315)
            if hotel:
                uv = (0.008 if i < 0 else 0.756, 0.685, 0.236, 0.30)
            arc(s, bay, -2.55, 0.2, 5.34, interiors, uv)
            for side in [-1, 1]:
                shelf(s + side * (bay / 2 - 0.1), 0.19, -5.6, 0.02, 0.2, 5.35, wall)
            shelf(s, bay, -0.47, 0.02, 0.2, 0.27, wall)
            arc(s, bay, -0.17, 0.47, 5.06, glass)
            arc(s, bay, 0.03, 0.42, 0.04, strip)
            if not hotel:
                # Stepped plinths, with brass rails and a freestanding showcase.
                for j in (-1, 0, 1):
                    t = s + j * 1.18
                    z = 0.91 if j else 1.23
                    shelf(t, 1.07, -1.76, -0.84, 0.2, z - 0.2, cream if i > 0 else teal)
                    shelf(t, 1.09, -1.78, -0.82, z, 0.045, gold)
                    arc(t, 1.07, -0.83, z + 0.05, 0.68, glass)
                    shelf(t, 1.09, -1.78, -0.82, z + 0.73, 0.032, metal)
                    for k in (-1, 1):
                        b.rod(
                            p(t + k * 0.52, -0.84, z),
                            p(t + k * 0.52, -0.84, z + 0.73),
                            0.016,
                            gold,
                            n=5,
                        )
                        b.rod(
                            p(t + k * 0.19, -1.27, z + 0.05),
                            p(t + k * 0.19, -1.27, z + 0.29),
                            0.105,
                            gold if i < 0 else opal,
                            n=8,
                        )
            continue
        if hotel:
            # The two drum doors occupy the centre. Leave a real opening behind them.
            if i:
                t = s * 1.15
                arc(t, bay * 0.7, -0.4, 0.2, 5.36, glass)
                shelf(t, 0.2, -0.5, 0.04, 0.2, 5.4, bronze)
                for k in (-1, 1):
                    b.rod(
                        p(t + k * 1.1, -2.6, 0.2),
                        p(t + k * 1.1, -2.6, 5.55),
                        0.18,
                        cream,
                        n=12,
                    )
            continue
        # Three paired entrance doors below a continuous illuminated transom.
        for k in range(-2, 3):
            shelf(s + k * bay / 4, 0.078, -0.92, -0.71, 0.2, 5.35, metal)
        arc(s, bay, -0.85, 0.2, 5.32, glass)
        for z, h, m in (
            (0.21, 0.18, wall),
            (1.34, 0.058, ruby),
            (1.43, 0.032, white),
            (3.47, 0.38, wall),
            (3.86, 0.065, lit),
        ):
            arc(s, bay, -0.70, z, h, m)
        for k in [-1, 1]:
            t = s + k * 0.14
            b.rod(p(t, -0.57, 0.8), p(t, -0.57, 2.17), 0.036, gold)
            for z in (0.95, 2):
                b.rod(p(t, -0.57, z), p(t, -0.85, z), 0.025, gold)
            shelf(s + k * bay * 0.46, 0.32, -4.25, -3.8, 0.2, 5.4, cream)
        shelf(s, bay * 0.69, -0.65, 1.45, 0.179, 0.028, charcoal)
    # Concealed strip lighting inside the canopy rim.
    arc(0, width, 0.09, 5.56, 0.09, strip)
    if hotel:
        velvet = material("Entry runner", "7e2525", 0.96)
        shelf(0, bay * 1.62, -2.45, 3.4, 0.181, 0.028, velvet)
        for k in [-1, 1]:
            t = k * bay * 0.88
            for d in (0.78, 2.46):
                b.rod(p(t, d, 0.16), p(t, d, 0.25), 0.25, bronze, n=10)
                b.rod(p(t, d, 0.25), p(t, d, 1.18), 0.047, gold)
                b.rod(p(t, d, 1.15), p(t, d, 1.26), 0.079, gold, tip=0.062, n=10)
            cord = [
                p(t, 0.78 + 1.68 * j / 8, 1.11 - 0.25 * sin(pi * j / 8))
                for j in range(9)
            ]
            for u, v in pairwise(cord):
                b.rod(u, v, 0.032, velvet, n=6)
    else:
        for k in (-1, 1):
            t = k * bay * 1.5
            shelf(t, 0.72, -0.61, 0.31, 0.16, 5.57, wall)
            for j in range(-2, 3):
                shelf(t + 0.134 * j, 0.052, 0.31, 0.39, 0.32, 5.15, gold)


def canopy_garden(polar, angle, radius):
    """Repeat one planted trough along the hotel canopy, leaving the letters clear."""
    rand = random.Random(629)
    b = Batch("Jinling trailing vines")
    greens = [material("Ivy", color) for color in ("1e3824", "375234", "536f43")]
    b.box(0, 0, 0, 1.04, 0.59, 0.24, greens[0])
    for i in range(30):
        x = (i - 14.5) / 30
        drop = rand.uniform(0.26, 0.83)
        for j in range(10):
            f = j / 9
            base = (
                x + 0.04 * sin(i + f * 4),
                -0.36 * f,
                0.24 + 0.15 * sin(pi * f) - f * f * drop,
            )
            spray(
                b,
                base,
                rand.uniform(-pi, 0),
                rand.uniform(0.13, 0.23),
                0.065,
                rand.uniform(-0.16, 0.17),
                rand.choice(greens),
            )
    data = b.mesh()
    for i in range(-14, 15):
        t = i / (radius + 4.34)
        x, y, z = polar(t, 4.34, 6.58)
        place(
            data,
            x,
            y,
            angle + t,
            (
                1,
                1,
                rand.uniform(0.43, 0.58) if abs(i) < 4 else rand.uniform(0.82, 1.42),
            ),
        ).location.z = z


def arcade_fittings():
    panels = []
    for text, tint in [("咖 啡", "543128"), ("书 店", "234840"), ("珠 宝", "342e38")]:
        b = Batch("Arcade fascia")
        enamel = material("Enamel " + text, tint, 0.38)
        b.box(0, -0.34, 4.35, 5.8, 0.72, 0.72, enamel)
        b.box(0, -0.7, 4.34, 5.82, 0.05, 0.045, bronze)
        sign(b, text, 0, -0.705, 4.41, 3.1, 0.58, bg="#" + tint)
        # Double-sided hanging lightbox, visible looking along the arcade.
        for y in (-0.88, -1.58):
            b.box(0, y, 4.27, 0.042, 0.042, 1.58, charcoal)
        b.box(0, -1.23, 3.15, 0.18, 1.04, 1.24, bronze)
        for side in (-1, 1):
            for i, char in enumerate(text.split()):
                sign(
                    b,
                    char,
                    side * 0.095,
                    -1.23,
                    3.77 - i * 0.56,
                    0.98,
                    0.56,
                    side * pi / 2,
                    bg="#" + tint,
                )
        panels.append(b.mesh())
    return panels


fascias = arcade_fittings()


def podium(site, h, wall, trim, suites):
    """Glazed street floor below a rounded, panelled podium."""
    x, y, r = site
    hotel = y > 0
    central = x < 0 and not hotel
    b = Batch(
        "Jinling arcade"
        if hotel
        else "Central department store"
        if central
        else "Xinbai podium"
    )
    cx, cy, a = corner(*site)

    def outline(d):
        return rect(x, y, 91 + 2 * d, 91 + 2 * d, r + d, 32)

    def polar(theta, d, z):
        return cx + (r + d) * sin(a + theta), cy - (r + d) * cos(a + theta), z

    def band(d, z, height, m):
        b.slab(outline(d), z, z + height, m)

    band(-5.82, 0.1, 8.6, shops)
    band(0, 8.65, h - 8.65, wall)
    entry = Batch(b.name + " forecourt")
    entry.slab(outline(3.5), 0.106, 0.158, lit_paving)
    place_paving(entry)
    band(0.48, 8.52, 0.44, charcoal)
    band(0.51, 8.86, 0.075, strip)
    band(0.36, h - 0.45, 0.56, trim)
    band(0.38, h - 0.56, 0.085, strip)
    band(-0.48, h + 0.11, 0.13, roof)
    # Retail suites reuse the Deji interior meshes. Arcades face the street;
    # the inset lobby is kept free of columns at the main doors.
    path = outline(0)
    # Shared vertices at curved corners keep the cantilever watertight.
    canopy = []
    for px, py in path:
        projection = (px - cx) * sin(a) - (py - cy) * cos(a)
        canopy.append(1.86 + 2.64 * min(1, max(0, (projection / r - 0.79) / 0.12)))
    offsets = {d: outline(d) for d in set(canopy)}
    front = [offsets[d][i] for i, d in enumerate(canopy)]
    inner = outline(-5.95)
    for i, (ax, ay) in enumerate(path):
        bx, by = path[i - 1]
        length = math.hypot(ax - bx, ay - by)
        yaw = math.atan2(ay - by, ax - bx)

        def at(t, d, z, bx=bx, by=by, yaw=yaw):
            return bx + t * cos(yaw) + d * sin(yaw), by + t * sin(yaw) - d * cos(yaw), z

        def panel(t, d, w, depth, z, height, m):
            b.slab(
                [
                    at(t + u, d + v, 0)[:2]
                    for u, v in [
                        (-w / 2, 0),
                        (w / 2, 0),
                        (w / 2, -depth),
                        (-w / 2, -depth),
                    ]
                ],
                z,
                z + height,
                m,
            )

        main_corner = length < 5 and math.cos(yaw - a) > math.sqrt(0.5)
        if central and main_corner:
            # The northeast quadrant has its own entrance and canopy.
            panel(0, 0.24, 0.072, 0.27, 11.54, h - 11.7, silver)
            for z in range(12, h, 3):
                panel(length / 2, 0.055, length, 0.076, z, 0.043, silver)
            continue
        if length > 5:
            count = round(length / 7.4)
            for k in range(count):
                if not hotel and cos(yaw - a) > 0 and k % 2 == 0:
                    place(
                        fascias[(i + k) % 3],
                        *at((k + 0.5) * length / count, 0, 0)[:2],
                        yaw,
                    )
                for data in suites[(i + k) % 3]:
                    place(
                        data,
                        *at((k + 0.5) * length / count, 0, 0)[:2],
                        yaw,
                        (length / count / (59 / 8), 1, 1),
                    )
            # Narrow illuminated cases on the piers between shop windows.
            if cos(yaw - a) > 0:
                for k in range(1, count, 3):
                    t = k * length / count
                    panel(t, 0.44, 1.38, 0.51, 0.26, 2.83, dark)
                    u = ((i + k) % 4) * 0.25 + 0.004
                    b.face(
                        [
                            at(t + dx, 0.45, z)
                            for dx, z in [
                                (-0.62, 0.51),
                                (0.62, 0.51),
                                (0.62, 3),
                                (-0.62, 3),
                            ]
                        ],
                        retail,
                        [(u, 0.008), (u + 0.242, 0.008), (u + 0.242, 0.49), (u, 0.49)],
                    )
        elif not main_corner:
            depth = -0.42
            b.face(
                [
                    at(t, depth, z)
                    for t, z in [(0, 0.16), (length, 0.16), (length, 8.55), (0, 8.55)]
                ],
                glass,
            )
            panel(0, depth + 0.05, 0.1, 0.18, 0.16, 8.4, trim)
            panel(length / 2, depth + 0.08, length, 0.18, 4.55, 0.15, trim)
            if i % 3 == 0:
                panel(0, 0.12, 0.54, 0.73, 0.16, 8.4, trim)
                panel(0, 0.15, 0.59, 0.78, 0.16, 0.36, dark)
        # Keep suspension rods clear of the corner lettering.
        section = [front[i - 1], front[i], inner[i], inner[i - 1]]
        b.slab(section, 5.96, 6.14, trim)
        b.face([(*xy, 5.84) for xy in reversed(section)], charcoal)
        b.face(
            [
                (*xy, z)
                for xy, z in [
                    (front[i - 1], 5.84),
                    (front[i], 5.84),
                    (front[i], 5.96),
                    (front[i - 1], 5.96),
                ]
            ],
            strip,
        )
        n = max(1, round(length / 2.3))
        for k in range(n):
            t = k * length / n
            if math.cos(yaw - a) < 0.746:
                b.rod(at(t, 0.03, 8.54), at(t, 1.64, 6.16), 0.039, silver, n=5)
            b.rod(at(t, 1.23, 5.85), at(t, 1.23, 5.79), 0.114, opal, n=10)
        if length > 5 and not hotel and cos(yaw - a) > 0:
            # A sunken campaign panel between the two stair towers.
            half = min(length * 0.138, 6.6)
            lo, hi = (13.6, 27.7) if central else (14.8, 31.3)
            panel(
                length / 2,
                0.59,
                half * 2 + 0.56,
                0.39,
                lo - 0.3,
                hi - lo + 0.6,
                charcoal,
            )
            panel(
                length / 2,
                0.65,
                half * 2 + 0.26,
                0.08,
                lo - 0.13,
                hi - lo + 0.26,
                silver,
            )
            u = 0.004 + 0.25 * ((i // 33 + int(central) * 2) % 4)
            b.face(
                [
                    at(length / 2 + t, 0.68, z)
                    for t, z in [(-half, lo), (half, lo), (half, hi), (-half, hi)]
                ],
                retail,
                [(u, 0.012), (u + 0.24, 0.012), (u + 0.24, 0.489), (u, 0.489)],
            )
        if length > 5 and not hotel:
            # Glazed stair cores interrupt the long runs of vertical fins.
            for center in (0.2 * length, 0.8 * length):
                panel(center, 0.49, 5.24, 0.52, 9, h - 9.5, smoke)
                for j in range(-2, 3):
                    panel(center + 1.21 * j, 0.62, 0.087, 0.18, 9, h - 9.5, silver)
                for z in range(10, h - 1, 4):
                    panel(
                        center, 0.56, 5.2, 0.1, z, 0.27, strip if central else lavender
                    )
            panel(length / 2, 0.52, length, 0.54, 9, 1.34, charcoal)
            panel(length / 2, 0.54, length, 0.16, 10.31, 0.09, strip)
        if hotel:
            panel(length / 2, 0.12, length, 0.18, 11, 4.8, teal)
            panel(length / 2, 0.45, length, 0.52, 10.7, 0.34, white)
        n = max(1, round(length / (2.6 if hotel else 1.46 if central else 0.74)))
        for k in range(n):
            t = k * length / n
            panel(t, 0.32, 0.14 if central else 0.23, 0.38, 9, h - 9.5, trim)
            if not hotel and k % 3 == 0:
                panel(t, 0.34, 0.046, 0.042, 9, h - 9.5, opal if central else lavender)
        if not hotel:
            for z in range(12, int(h) - 1, 4):
                panel(length / 2, 0.035, length, 0.08, z, 0.075, silver)
    if hotel:
        # Low parapets, paired steps and a planted roof edge at the hotel.
        for offset in (-1.8, -0.5):
            outline_path = outline(offset)
            for j, (px, py) in enumerate(outline_path):
                b.rod(
                    (*outline_path[j - 1], h + 0.52),
                    (px, py, h + 0.52),
                    0.39,
                    lawn,
                    n=8,
                )
    for k in [-1, 1]:
        b.box(x + k * 17, y, h + 0.24, 16, 11, 2.2, roof)
        for u in range(4):
            px = x + k * 17 + u * 3 - 4.5
            b.box(px, y, h + 2.44, 2.6, 6, 1.4, silver)
            for v in [-1.4, 1.4]:
                b.rod((px, y + v, h + 3.81), (px, y + v, h + 4), 1.06, charcoal, n=16)

    def ribbon(width, depth, z, height, mat):
        # Constant angular extent across the bezel and the active pixels.
        for k in range(48):
            lo, hi = (k / 48 - 0.5) * width / r, ((k + 1) / 48 - 0.5) * width / r
            b.face(
                [
                    polar(lo, depth, z),
                    polar(hi, depth, z),
                    polar(hi, depth, z + height),
                    polar(lo, depth, z + height),
                ],
                mat,
                [(k / 48, 0), ((k + 1) / 48, 0), ((k + 1) / 48, 1), (k / 48, 1)],
            )

    if not central:
        arcade(b, polar, r, partial(street_entrance, hotel=hotel))
    if hotel:
        ribbon(22, 0.54, 8.18, 8.75, teal)
        ribbon(22, 0.60, 16.84, 0.18, gold)
        ribbon(22, 0.62, 8.18, 0.19, gold)
        for i in range(-9, 10):
            t = i * 0.071
            b.rod(polar(t, 0.58, 8.34), polar(t, 0.58, 16.86), 0.055, silver, n=6)
        ribbon(22, 0.62, 12.48, 0.22, silver)
        # Face the stone piers toward the square, with the name on the entrance pier.
        for side in [-1, 1]:
            px, py, _ = polar(side * 0.44, 3, 0)
            for half, top, finish in [(0.78, 6.56, cream), (0.85, 0.66, dark)]:
                b.slab(
                    [
                        (
                            px + half * (u * cos(a) + v * sin(a)),
                            py + half * (u * sin(a) - v * cos(a)),
                        )
                        for u, v in [(-1, 1), (1, 1), (1, -1), (-1, -1)]
                    ],
                    0.16,
                    top,
                    finish,
                )
            if side == -1:
                for j, ch in enumerate("金陵饭店"):
                    lettering(
                        b,
                        ch,
                        px + sin(a) * 0.81,
                        py - cos(a) * 0.81,
                        4.84 - j * 1.05,
                        a,
                        0,
                        0.97,
                        0,
                        dark,
                    )
            px, py, _ = polar(side * 0.133, -0.62, 0)
            b.rod((px, py, 0.2), (px, py, 4.48), 0.086, gold, n=12)
            for j in range(32):
                angle = a + j * pi / 16
                if abs(cos(angle + pi / 32 - a)) > 0.84:
                    continue

                def drum(i, z, px=px, py=py, angle=angle):
                    t = angle + i * pi / 16
                    return px + 1.63 * sin(t), py - 1.63 * cos(t), z

                b.face(
                    [drum(0, 0.23), drum(1, 0.23), drum(1, 4.48), drum(0, 4.48)], glass
                )
                for z in (0.26, 4.39):
                    b.rod(drum(0, z), drum(1, z), 0.046, gold, n=6)
                if j % 4 == 0:
                    b.rod(drum(0, 0.21), drum(0, 4.48), 0.044, gold, n=6)
            b.rod((px, py, 4.48), (px, py, 4.76), 1.68, gold, n=36)
            for i in range(4):
                t = i * pi / 2
                edge = (px + 1.58 * cos(t), py + 1.58 * sin(t))
                b.rod((*edge, 0.22), (*edge, 4.48), 0.039, gold, n=6)
                b.rod((px, py, 1.22), (*edge, 1.22), 0.036, gold, n=6)
                b.face(
                    [
                        (px + u * cos(t), py + u * sin(t), z)
                        for u, z in [(0, 0.17), (1.58, 0.17), (1.58, 4.48), (0, 4.48)]
                    ],
                    glass,
                )
        canopy_garden(polar, a, r)
        ribbon(23, 4.55, 5.85, 0.74, dark)
        ribbon(23, 4.57, 6.42, 0.08, strip)
        lettering(b, "JINLING HOTEL", cx, cy, 6.15, a, r + 4.62, 0.52, 0.42, opal)
    elif central:
        arcade(b, polar, r, central_arcade)
        ribbon(37, 0.58, 8.1, 3.4, smoke)
        # A deep, square portal motif between the two inscriptions.
        for z in (8.93, 10.46):
            ribbon(1.72, 0.79, z, 0.18, opal)
        for t in (-0.03, 0.03):
            b.rod(polar(t, 0.77, 9.0), polar(t, 0.77, 10.54), 0.095, opal, n=8)
        ribbon(0.66, 0.82, 9.24, 0.62, gold)
        lettering(b, "中央商场", cx, cy, 9.77, a - 0.269, r + 0.81, 1.58, 1.99, opal)
        lettering(b, "THE CENTRAL", cx, cy, 9.77, a + 0.278, r + 0.81, 1.25, 0.91, opal)
        ribbon(36, 0.54, 11.46, 16.92, charcoal)
        ribbon(35.3, 0.59, 11.83, 16.18, media_wall("River", False))
        for z in [11.34, 28.36]:
            ribbon(36.5, 0.61, z, 0.12, opal)
        for t in [-0.75, 0.75]:
            b.rod(polar(t, 0.4, 0.18), polar(t, 0.4, h), 0.53, silver, n=12)
    else:
        ribbon(27, 0.52, 6.15, 4.55, charcoal)
        lettering(b, "南京新百", cx, cy, 8.37, a, r + 0.7, 1.32, 1.62, opal)
        ribbon(29, 0.56, 12.5, 15.28, smoke)
        ribbon(28.28, 0.6, 12.88, 14.52, media_wall("Brocade", True))
        lettering(b, "新百", cx, cy, 34.2, a + 0.43, r + 0.61, 2.35, 2.34, ruby)
        lettering(b, "CENBEST", cx, cy, 32.43, a + 0.43, r + 0.62, 0.86, 0.64, ruby)
    place(b.mesh())


def deji():
    """Continuous curved podium, with an open arcade and inset shop interiors."""
    b = Batch("Deji podium")
    brass = material("Satin champagne", "ceac7d", 0.31, 0.76)
    edge = material("Honey anodised edge", "f0d29a", 0.23, 0.67)
    frame = material("Oil rubbed bronze", "423833", 0.32, 0.62)
    reveal = material("Shadow gap", "211e20", 0.79)
    walnut = material("Smoked oak", "80513a", 0.48)
    stone = pbr(
        material("Honed limestone", "ebd9ba", 0.62),
        diff=ImageEnhance.Brightness(scan("concrete_wall_004", "Diffuse")).enhance(
            1.22
        ),
        strength=0.16,
        roughness=wall_grain.point(lambda x: 76 + x * 0.33),
    )
    pane = material("Insulated blue glass", "344b56", 0.135, 0.62)
    diode = material("Windows Cove", "ffdfaa", 0.31, 0.08, 3.4)
    lettering_mat = material("Windows Lettering", "ffedca", 0.27, 0.28, 1.7)

    def boutique(index):
        bay = Batch("Deji gallery")
        w = 59 / 8
        backdrop = [walnut, stone, frame][index]
        accent = [edge, dark, cream][index]
        bay.box(0, 5.55, 0.14, w, 0.24, 8.4, backdrop)
        bay.box(0, 3, 5.22, w, 5.4, 0.15, walnut)
        bay.box(0, 3, 0.15, w, 5.45, 0.05, dark)
        bay.box(0, 0.58, 5.3, w, 0.18, 3.14, pane)
        bay.box(0, 0.41, 3.7, w, 0.17, 0.05, diode)
        bay.box(0, 5.33, 4.94, w, 0.13, 0.18, diode)
        detail = Batch("Shop fittings")
        for j in range(24):
            x = (j - 11.5) * 0.3
            detail.box(
                x, 5.3, 0.2, 0.075, 0.16, 4.75, brass if j % 3 == 0 else backdrop
            )
            detail.box(x, 3, 5.1, 0.08, 5, 0.12, frame)
        for side in (-1, 1):
            x = side * 2.35
            # The display atlas replaces remote shelf geometry, leaving the
            # foreground plinths and hanging lamps to provide parallax.
            if index == 2:
                bay.box(x, 4.87, 0.2, 1.95, 0.65, 4.12, reveal)
                for j in range(5):
                    z = 0.52 + j * 0.73
                    detail.box(x, 4.46, z, 1.9, 0.57, 0.065, brass)
                    detail.box(x, 4.31, z - 0.03, 1.8, 0.036, 0.03, diode)
                    for k in (-1, 0, 1):
                        detail.box(
                            x + k * 0.53,
                            4.44,
                            z + 0.065,
                            0.29,
                            0.24,
                            0.28 + 0.09 * ((k + j) % 3),
                            [accent, walnut, cream][(k + j) % 3],
                            0.035,
                        )
            for y in (1.25, 3.68):
                detail.rod((x, y, 5.18), (x, y, 4.94), 0.11, frame)
                detail.rod((x, y, 4.94), (x, y, 4.92), 0.085, diode)
            bay.box(side * 3.61, 3, 0.18, 0.15, 5.2, 5.1, stone)
            bay.box(side * 3.45, 2.09, 0.2, 0.045, 3.1, 4.9, accent)
        if index == 2:
            half = 1.32
            mat = retail
            u, v, du, dv = 0.754, 0.01, 0.242, 0.48
        else:
            half = 3.42
            mat = interiors
            u, v, du, dv = (0.504 if index == 0 else 0.004), 0.01, 0.49, 0.316
        bay.face(
            [
                (-half, 4.96, 0.22),
                (half, 4.96, 0.22),
                (half, 4.96, 4.9),
                (-half, 4.96, 4.9),
            ],
            mat,
            [(u, v), (u + du, v), (u + du, v + dv), (u, v + dv)],
        )
        # Hanging light sculpture, with individual suspended opal pendants.
        for j in range(9):
            t = 2 * pi * j / 9
            x, y, z = 1.16 * cos(t), 2.96 + 0.65 * sin(t), 3.55 + 0.65 * cos(t + index)
            detail.rod((x, y, z), (x, y, 5.16), 0.009, frame, n=5)
            detail.rod((x, y, z), (x, y, z + 0.18), 0.056, brass)
            detail.orb(x, y, z - 0.14, 0.155, 0.155, 0.155, lettering_mat, 12)
        for j in range(3):
            x = (j - 1) * 1.28
            z = 0.78 + 0.34 * ((j + index) % 3)
            bay.box(x, 1.48, 0.2, 0.94, 0.84, z, stone, 0.06)
            detail.box(x, 1.48, z + 0.2, 0.96, 0.86, 0.055, brass, 0.06)
            if index == 0:
                for k in range(4):
                    detail.rod(
                        (x, 1.48, z + 0.26 + k * 0.23),
                        (x, 1.48, z + 0.49 + k * 0.23),
                        [0.19, 0.33, 0.15, 0.08][k],
                        accent,
                        [0.33, 0.15, 0.08, 0.11][k],
                        20,
                    )
            elif index == 1:
                detail.box(
                    x,
                    1.48,
                    z + 0.26,
                    0.53,
                    0.25,
                    0.37,
                    walnut if j == 1 else dark,
                    0.055,
                    3,
                )
                detail.box(x, 1.344, z + 0.4, 0.1, 0.03, 0.081, edge)
                for k in range(12):

                    def grip(t, x=x, z=z):
                        return x + 0.136 * cos(t), 1.48, z + 0.62 + 0.176 * sin(t)

                    detail.rod(grip(k * pi / 12), grip((k + 1) * pi / 12), 0.014, frame)
            else:
                detail.orb(x, 1.48, z + 0.59, 0.34, 0.32, 0.34, edge, 16)
        for j in range(4):
            x = w * (j / 4 - 0.5)
            bay.face(
                [
                    (x, 0.32, 0.19),
                    (x + w / 4, 0.32, 0.19),
                    (x + w / 4, 0.32, 5.23),
                    (x, 0.32, 5.23),
                ],
                glass,
            )
            bay.box(x, 0.31, 0.16, 0.055, 0.15, 8.29, frame)
        x = -w / 2
        bay.box(0, 0.27, 0.22, w, 0.18, 0.15, bronze)
        bay.box(0, 0.17, 0.37, w, 0.04, 0.03, strip)
        bay.box(0, 0.27, 4.95, w, 0.24, 0.24, frame)
        bay.box(0, 0.12, 4.92, w, 0.05, 0.04, opal)
        bay.box(x, 0.06, 0.15, 0.63, 0.88, 8.28, stone, 0.08, 3)
        for z in (0.16, 0.46, 3.54, 5.24, 8.24):
            bay.box(x, 0.06, z, 0.66, 0.91, 0.08, brass, 0.08, 3)
        bay.box(x, 0.06, 0.16, 0.69, 0.94, 0.29, dark, 0.08, 3)
        for dx in (-0.19, 0.19):
            bay.box(x + dx, -0.39, 0.54, 0.024, 0.04, 4.68, brass)
        return bay.mesh(), detail.mesh()

    # Decorative details must not change street tree or skyline placement.
    state = rng.getstate()
    suites = [boutique(i) for i in range(3)]
    rng.setstate(state)

    # Concentric offsets keep the paving, fascia and soffit joints aligned.
    def outline(depth):
        return rect(85, 85, 91 - 2 * depth, 91 - 2 * depth, 16 - depth, 24)

    def ring(front, back, z, height, mat):
        outer, inner = outline(front), outline(back)
        for j in range(len(outer)):
            # Only the continuous skin, no duplicate end caps between panels.
            points = [outer[j - 1], outer[j], inner[j], inner[j - 1]]
            low = [(*p, z) for p in points]
            high = [(*p, z + height) for p in points]
            b.face(high, mat)
            b.face(low[::-1], mat)
            for k in (0, 2):
                u, v = math.dist(points[k], points[k + 1]) / 4, height / 4
                b.face(
                    [low[k], low[k + 1], high[k + 1], high[k]],
                    mat,
                    [(0, 0), (u, 0), (u, v), (0, v)],
                )

    b.slab(outline(6), 0.1, 10, reveal)
    b.slab(outline(0.42), 10, 31.8, pane)
    apron = Batch("Deji forecourt")
    outer, inner = outline(-4.4), outline(6)
    for j in range(len(outer)):
        apron.slab(
            [outer[j - 1], outer[j], inner[j], inner[j - 1]], 0.112, 0.142, lit_paving
        )
    place_paving(apron)
    for offset in [-4.38, -4.14, -1.75, -1.65, 0]:
        ring(offset, offset + 0.065, 0.143, 0.004, dark)
    for z in [10, 14.2, 18.4, 22.6, 26.8, 31]:
        ring(0.22, 0.52, z, 0.77, frame)
        ring(0.11, 0.35, z + 0.64, 0.08, brass)
    ring(-0.48, 0.6, 31.6, 0.48, brass)
    ring(-0.51, 0.56, 31.55, 0.05, diode)
    # A fluted screen opens across the corner; thin returns catch grazing light.
    path = outline(0)
    for i, (x, y) in enumerate(path):
        px, py = path[i - 1]
        dx, dy = x - px, y - py
        length = math.hypot(dx, dy)
        u, v = dx / length, dy / length

        def pt(t, d, z, px=px, py=py, u=u, v=v):
            return px + u * t - v * d, py + v * t + u * d, z

        def fin(t, w, d1, d2, z, h, mat):
            corners = [
                pt(t + a, d, 0)[:2]
                for a, d in [(-w / 2, d1), (w / 2, d1), (w / 2, d2), (-w / 2, d2)]
            ]
            b.slab(corners, z, z + h, mat)

        count = max(1, round(length / 1.05))
        for j in range(count):
            t = j * length / count
            fx, fy, _ = pt(t, 0, 0)
            c = min(1, abs(fx - fy) / 25) if max(fx, fy) < 68 else 1
            bottom = 10.1 + 6.5 * (1 - c * c) ** 3
            fin(t, 0.095, 0.13, 0.48, 10, 21.6, frame)
            fin(t, 0.18, -0.36, 0.23, bottom, 31.6 - bottom, brass)
            fin(t, 0.21, -0.39, -0.35, bottom, 31.6 - bottom, edge)
        if length < 2:
            # Double-height glazed rotunda with a recessed second skin.
            if max(x, y) < 56:
                # A single panorama on the curved rear wall, with mullions,
                # glass and pendant lights in front. Keep the sign clear.
                rear = outline(5.75)
                start = (i - 1) % 25
                for z, high, v0, dv in [
                    (0.16, 5.32, 0.357, 0.305),
                    (5.32, 10, 0.674, 0.319),
                ]:
                    b.face(
                        [
                            (*rear[k], h)
                            for k, h in [(i - 1, z), (i, z), (i, high), (i - 1, high)]
                        ],
                        interiors,
                        [
                            (0.005 + 0.99 * (start + j) / 24, v0 + dy)
                            for j, dy in [(0, 0), (1, 0), (1, dv), (0, dv)]
                        ],
                    )
                fin(length / 2, length + 0.01, 1.05, 5.78, 5.21, 0.16, frame)
                fin(length / 2, length + 0.01, 1.02, 1.07, 5.24, 0.05, opal)
                fin(length / 2, length + 0.01, 0.61, 0.69, 1.36, 0.035, brass)
                layers = [(0.68, glass)]
            else:
                layers = [(0.68, glass), (5.75, walnut)]
            for depth, mat in layers:
                edge_path = outline(depth)
                b.face(
                    [
                        (*edge_path[k], z)
                        for k, z in [(i - 1, 0.15), (i, 0.15), (i, 10), (i - 1, 10)]
                    ],
                    mat,
                )
            fin(0, 0.075, 0.57, 0.8, 0.15, 9.85, frame)
            fin(0, 0.085, 5.55, 5.85, 0.15, 9.85, brass)
            if max(x, y) < 56 and i % 4 == 0:
                for t in (-0.16, 0.16):
                    b.rod(pt(t, 0.48, 1), pt(t, 0.48, 2.4), 0.026, edge)
                    for z in (1.12, 2.28):
                        b.rod(pt(t, 0.48, z), pt(t, 0.72, z), 0.022, brass)
            if i % 6 == 0:
                b.rod(pt(0, 3, 0.15), pt(0, 3, 10), 0.29, stone, n=20)
        else:
            # One structural bay spans two shop windows. Reuse the fitted bays.
            for j in range(8):
                for part in suites[j % 3]:
                    place(part, *pt((j + 0.5) * length / 8, 0, 0)[:2], math.atan2(v, u))
        # Laminated glass canopy on tapered ribs and suspension stays.
        for j in range(max(1, round(length / 2))):
            t = j * length / max(1, round(length / 2))
            b.rod(pt(t, -3.55, 5.55), pt(t, 0.58, 5.55), 0.042, frame, 0.12)
            b.rod(pt(t, -3.34, 5.62), pt(t, 0.06, 8.31), 0.02, silver)
            b.rod(pt(t, -3.34, 5.62), pt(t, -3.19, 5.75), 0.046, brass)
            b.rod(pt(t, -1.8, 5.5), pt(t, -1.8, 5.44), 0.085, diode)
    for d1, d2, z, h, mat in [
        (-3.58, 0.7, 5.61, 0.035, glass),
        (-3.64, -3.48, 5.45, 0.25, brass),
        (-3.65, -3.47, 5.48, 0.035, diode),
        (-0.08, 0.75, 3.55, 0.14, frame),
        (-0.26, 0.8, 8.45, 1.55, stone),
        (-0.4, 0.8, 8.4, 0.08, brass),
        (-0.41, 0.65, 9.89, 0.06, diode),
        (-0.45, 0.8, 9.96, 0.15, frame),
        (0.59, 0.83, 5.84, 0.12, frame),
        (1.15, 5.95, 9.84, 0.15, walnut),
        (2.25, 2.36, 9.75, 0.09, diode),
        (4.15, 4.25, 9.75, 0.09, diode),
        (0.02, 0.73, 0.15, 0.11, frame),
    ]:
        ring(d1, d2, z, h, mat)

    # Pendant installation suspended behind the entrance glazing.
    art = Batch("Deji atrium")
    for i in range(49):
        angle = -pi / 4 + (i - 24) * 0.019
        radius = 12.9 + 0.57 * sin(i * 0.54)
        x, y = 55.5 + radius * sin(angle), 55.5 - radius * cos(angle)
        z = 5.5 + 1.22 * cos(i * 0.24) + 0.64 * sin(i * 0.76)
        art.rod((x, y, z), (x, y, 9.86), 0.012, brass, n=5)
        art.rod((x, y, z - 0.64), (x, y, z), 0.064, diode if i % 3 else edge, n=10)
    place(art.mesh())

    lettering(
        b, "德基广场", 55.5, 55.5, 12.98, -pi / 4, 16.08, 1.59, 1.63, lettering_mat
    )
    lettering(
        b, "DEJI PLAZA", 55.5, 55.5, 11.74, -pi / 4, 16.06, 0.66, 0.48, lettering_mat
    )
    place(b.mesh())
    return suites


def guest_windows():
    """One atlas shared by both towers, with matching day and night drapes."""
    mat = material("Windows Guest rooms", "ffffff", 0.19, 0.33, 1.15)
    rng = random.Random(1983)
    y, x = np.mgrid[0:96, 0:128]
    day = Image.new("RGB", (1024, 768))
    night = Image.new("RGB", day.size)
    for i in range(64):
        left, right = rng.randint(5, 62), rng.randint(66, 122)
        drape = (x < left) | (x > right)
        folds = (
            0.81 + 0.13 * np.cos(x * rng.uniform(0.52, 0.85)) + 0.06 * np.cos(x * 1.32)
        )
        # Recessed ceiling, a warm reading lamp and a dark sill.
        lamp = np.exp(-(((x - rng.choice([34, 94])) / 22) ** 2 + ((y - 53) / 21) ** 2))
        room = np.where(y < 16, 0.69, 0.36) + lamp * 0.7
        room[(y > 66) & (x > 23) & (x < 105)] *= 0.32
        light = np.where(drape, folds * 0.51, room)
        light *= np.clip((92 - y) / 14, 0.15, 1)
        sky = (1.05 - 0.32 * y / 96) * rng.uniform(0.83, 1.1)
        rgb = (
            sky[..., None] * [43, 86, 90]
            + np.where(drape, 48 * folds, 13 * room)[..., None]
        )
        at = (i % 8 * 128, i // 8 * 96)
        day.paste(Image.fromarray(rgb.astype(np.uint8)), at)
        if rng.random() < 0.36:
            tone = rng.choice([[255, 201, 135], [255, 222, 177], [233, 232, 208]])
            glow = light[..., None] * tone
            night.paste(Image.fromarray(np.minimum(glow, 255).astype(np.uint8)), at)
    map_texture(mat, day, "Base Color")
    map_texture(mat, night, "Emission Color")
    mat.use_backface_culling = True
    return mat


guest_glass = guest_windows()


def hotel_tower(x, y, w, d, height, floors, asia=False):
    b = Batch("Asia Pacific" if asia else "Jinling Hotel")
    windows = random.Random(1983 + floors)
    base = 19
    top = height - (8 if asia else 9)
    span = (top - base) / floors
    b.box(x, y, base, w - 0.92, d - 0.92, top - base, smoke, 1.7)
    # True reveals. The top and bottom of each opening share the same datum
    # with its precast sill, including the offset bays on the newer tower.
    for side in range(4):
        a = side * pi / 2
        length, depth = (w, d) if side % 2 == 0 else (d, w)

        def panel(t, z, width, h, m, offset=0, thick=0.66, a=a, depth=depth, side=side):
            u, v = cos(a), sin(a)
            b.box(
                x + t * u + (depth / 2 + offset - thick / 2) * v,
                y + t * v - (depth / 2 + offset - thick / 2) * u,
                z,
                width if not side % 2 else thick,
                thick if not side % 2 else width,
                h,
                m,
            )

        for signum in (-1, 1):
            panel(
                signum * (length / 2 - 1.46),
                base,
                2.94,
                height - base if asia else top - base + 1.05,
                white,
                0.05,
                2.92,
            )
        n = round((length - 6) / (6.3 if asia else 4.48))
        width = (length - 5.8) / n
        for row in range(floors):
            z = base + span * row
            panel(0, z, length - 5.8, span * 0.345, white)
            panel(0, z + span * 0.345, length - 5.8, 0.105, silver, 0.075)
            stagger = 0.5 if asia and row % 2 else 0
            for i in range(n + int(bool(stagger))):
                left = max(0, i - stagger)
                right = min(n, i + 1 - stagger)
                t = ((left + right) - n) * width / 2
                if left > 0:
                    panel(
                        (left - n / 2) * width,
                        z + span * 0.345,
                        0.55,
                        span * 0.655,
                        white,
                    )
                # One recessed quad per opening. Crop half bays on the newer tower.
                bay = (right - left) * width
                index = windows.randrange(64)
                u = (index % 8 + 0.025) / 8
                v = (7 - index // 8 + 0.035) / 8
                du, dv = 0.95 * (right - left) / 8, 0.93 / 8
                points = []
                for edge, floor in [(-1, 0.35), (1, 0.35), (1, 1), (-1, 1)]:
                    along, out = t + edge * bay / 2, depth / 2 - 0.405
                    points.append(
                        (
                            x + along * cos(a) + out * sin(a),
                            y + along * sin(a) - out * cos(a),
                            z + floor * span,
                        )
                    )
                b.face(
                    points,
                    guest_glass,
                    [(u, v), (u + du, v), (u + du, v + dv), (u, v + dv)],
                )
                panel(t, z + span * 0.37, 0.085, span * 0.63, charcoal, -0.36, 0.16)
        if asia:
            panel(0, top, length - 5.8, 8, white)
            panel(0, top + 0.1, length - 5.8, 1.2, charcoal, 0.04)
        else:
            panel(0, top, length - 5.8, 1.05, white)
            panel(0, top - 4, length - 5.8, 3.88, white, 0.12)
            lettering(
                b,
                "JINLING HOTEL",
                x + sin(a) * (depth / 2 + 0.24),
                y - cos(a) * (depth / 2 + 0.24),
                top - 1.85,
                a,
                0,
                2.15,
                1.61,
                charcoal,
            )
    b.box(x, y, top, w - 5.82, d - 5.82, 1 if not asia else 8, roof)
    if not asia:
        for z, r, h, m in [
            (1, 12.3, 1.2, steel),
            (2.2, 15, 0.95, white),
            (3.15, 14, 4.15, teal),
            (7.3, 15, 0.83, white),
            (8.13, 14, 0.87, cream),
        ]:
            b.rod((x, y, top + z), (x, y, top + z + h), r, m, n=64)
        for i in range(64):
            t = i * pi / 32
            b.box(
                x + 14 * cos(t), y + 14 * sin(t), top + 3.15, 0.16, 0.16, 4.15, silver
            )
    place(b.mesh())


suites = deji()
podium(hotel_site, 19, cream, white, suites)
podium(xinbai_site, 38, steel, silver, suites)
podium(central_site, 33, alabaster, silver, suites)
tower("Deji II", 108, 105, 39, 43, 32, 326, sky, 7, 4)
tower("Deji I", 63, 86, 36, 48, 32, 180, aqua, 5)
hotel_tower(-107, 107, 39, 39, 242, 53, True)
hotel_tower(-71, 67, 46, 33, 110.4, 24)
tower("Xinbai", 89, -90, 45, 42, 38, 188, aqua, 16, 10)
tower("Central Office", -100, -101, 45, 49, 33, 220, steel, 5)


def subway():
    b = Batch("Xinjiekou Metro")
    for i in range(21):
        b.box(0, -4.5 + i * 0.45, -3.55, 4.45, 0.455, 3.66 - i * 0.158, cream)
        b.box(0, -4.72 + i * 0.45, 0.109 - i * 0.158, 4.45, 0.052, 0.02, strip)
    for x in [-2.33, 2.33]:
        b.box(x, 0, -3.6, 0.26, 10.5, 3.98, dark)
        b.rod((x, -4.8, 1.37), (x, 4.8, 1.37), 0.058, silver)
    # Open onto a recessed landing. The passage continues under the plaza.
    b.box(0, 4.8, -0.42, 5, 0.24, 0.92, cream)
    # Dark anti-slip strips and recessed wall lights on the stairs.
    for k in range(21):
        b.box(0, -4.37 + k * 0.45, 0.111 - k * 0.158, 4.34, 0.036, 0.006, charcoal)
    for sign_x in (-1, 1):
        b.box(2.192 * sign_x, -0.12, -1.91, 0.046, 1.8, 1.8, steel)
        b.box(2.15 * sign_x, -0.12, -1.03, 0.043, 1.86, 0.08, strip)
    b.box(0, 5.2, -0.49, 4.2, 0.12, 0.07, strip)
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
        b.rod((x, -4.5, 1.05), (x, 4.5, -2.11), 0.049, charcoal)
        for i in range(0, 21, 4):
            y, z = -4.5 + i * 0.45, 0.11 - i * 0.158
            b.rod((x, y, z), (x, y, z + 0.94), 0.026, silver)
    # Continue the stairwell past the lower landing, where the walk turns
    # sideways. Recess the end wall so the passengers never pass through it.
    b.box(0, 7.24, -3.55, 5, 5.55, 0.50, dark)
    b.box(0, 9.98, -3.16, 5, 0.18, 3.18, charcoal)
    b.box(0, 7.3, -0.42, 5, 5.35, 0.22, charcoal)
    for j in range(9):
        b.box((j - 4) * 0.532, 9.86, -3.05, 0.524, 0.06, 2.55, cream)
    b.box(0, 9.78, -1.36, 4.92, 0.08, 0.19, teal)
    for x in (-2.27, 2.27):
        b.box(x, 1.9, -3.45, 0.115, 12.96, 3.55, cream)
        b.rod((x, -4.38, 0.21), (x, 4.48, -2.9), 0.025, lit, n=6)
        for j in range(7):
            b.box(x, -3.82 + 1.31 * j, -2.96, 0.13, 0.018, 3.06, silver)
    for y in (5.28, 7.88, 9.38):
        b.box(0, y, -0.464, 3.84, 0.116, 0.06, lit)
    for x in (-1.52, 1.52):
        b.rod((x, -5, 4.37), (x, 5, 3.17), 0.054, charcoal, n=6)
        b.rod((x, -5, 4.31), (x, 5, 3.11), 0.032, lit, n=6)
    # Fascia: Chinese name, Romanization and the two interchange lines.
    board = Image.new("RGB", (1536, 288), "#23343c")
    draw = ImageDraw.Draw(board)
    for label, sz, cx, cy in [
        ("新 街 口 站", 133, 701, 92),
        ("XINJIEKOU  STATION", 53, 701, 218),
    ]:
        draw.text(
            (cx, cy),
            label,
            font=ImageFont.truetype(ARGS.font, sz),
            anchor="mm",
            fill="#fffef2",
        )
    for cx, number, color in [(1149, "1", "#2298bf"), (1374, "2", "#ba4536")]:
        draw.rounded_rectangle((cx - 83, 61, cx + 83, 227), radius=24, fill=color)
        draw.text(
            (cx, 133),
            number,
            font=ImageFont.truetype(ARGS.font, 128),
            anchor="mm",
            fill="white",
        )
    draw.line(
        [(93, 190), (93, 91), (162, 168), (231, 91), (231, 190)], fill="white", width=23
    )
    draw.line([(68, 222), (257, 222)], fill="#45bbca", width=12)
    fascia = material("Windows Station", "ffffff", 0.43, 0.07, 0.93)
    for channel in ("Base Color", "Emission Color"):
        map_texture(fascia, board, channel)
    b.box(0, -5, 3.19, 5.24, 0.37, 1.072, silver)
    b.box(0, -5, 4.24, 5.24, 0.37, 0.114, teal)
    b.face(
        [
            (x, -5.203, z)
            for x, z in [(-2.57, 3.23), (2.57, 3.23), (2.57, 4.23), (-2.57, 4.23)]
        ],
        fascia,
        [(0, 0), (1, 0), (1, 1), (0, 1)],
    )
    data = b.mesh()
    for side in [-1, 1]:
        for d in [-1, 1]:
            place(data, side * 31, d * 65, 0 if d > 0 else pi)


subway()


def shared_cycle(paint, rubber, variant):
    """A parked step-through bicycle. Local +X is forward, z=0 touches the paving."""
    bike = Batch("Shared cycle")
    detail = Batch("Cycle hardware")

    # A swept rim has continuous faces even at low tessellation.
    def hoop(cx, cz, r, t, mat, lo=0, hi=2 * pi):
        last = None
        for i in range(33):
            a = lo + (hi - lo) * i / 32
            ring = []
            for j in range(6):
                v = j * pi / 3
                d = r + t * cos(v)
                ring.append((cx + d * cos(a), t * sin(v), cz + d * sin(a)))
            if last:
                for k in range(6):
                    bike.face([last[k - 1], last[k], ring[k], ring[k - 1]], mat)
            last = ring

    for x in (-0.53, 0.53):
        hoop(x, 0.333, 0.301, 0.032, rubber)
        hoop(x, 0.333, 0.269, 0.013, silver)
        hoop(x, 0.333, 0.359, 0.016, paint if x < 0 else charcoal, 0.17 * pi, 1.03 * pi)
        bike.rod(
            (x, -0.078, 0.333),
            (x, 0.078, 0.333),
            0.062 if x < 0 else 0.035,
            charcoal,
            n=10,
        )
        for k in range(20):
            a = k * pi / 10
            detail.rod(
                (x, 0.042 * (-1) ** k, 0.333),
                (x + 0.267 * cos(a), 0, 0.333 + 0.267 * sin(a)),
                0.0028,
                silver,
                n=4,
            )
    for side in (-1, 1):
        for end in [(-0.07, 0, 0.298), (-0.159, 0, 0.657)]:
            bike.rod((-0.53, side * 0.06, 0.333), end, 0.016, paint, n=6)
        bike.rod((0.53, side * 0.057, 0.333), (0.41, 0, 0.762), 0.019, paint, n=6)
        detail.rod(
            (-0.067, side * 0.116, 0.298),
            (-0.067 + side * 0.143, side * 0.116, 0.298),
            0.013,
            charcoal,
            n=6,
        )
        detail.box(
            -0.067 + side * 0.143, side * 0.166, 0.286, 0.083, 0.102, 0.026, rubber
        )
        bike.rod((0.36, 0, 1.014), (0.31, side * 0.24, 1.068), 0.014, silver, n=6)
        bike.rod(
            (0.31, side * 0.19, 1.057), (0.23, side * 0.302, 1.062), 0.023, rubber, n=8
        )
    bike.rod((-0.067, 0, 0.298), (-0.17, 0, 0.7), 0.035, paint)
    bike.rod((-0.146, 0, 0.648), (-0.21, 0, 0.841 + variant * 0.036), 0.017, silver)
    bike.box(-0.209, 0, 0.835 + variant * 0.036, 0.238, 0.188, 0.058, rubber, 0.052, 3)
    bike.rod((-0.083, 0, 0.342), (0.119, 0, 0.38), 0.038, paint)
    bike.rod((0.114, 0, 0.38), (0.405, 0, 0.766), 0.042, paint)
    bike.rod((0.417, 0, 0.721), (0.372, 0, 0.9), 0.036, paint)
    bike.rod((0.39, 0, 0.837), (0.36, 0, 1.024), 0.021, charcoal)
    bike.box(-0.31, -0.077, 0.293, 0.6, 0.044, 0.099, paint, 0.019)
    bike.rod((-0.067, -0.105, 0.298), (-0.067, 0.098, 0.298), 0.092, charcoal, n=12)
    # Shallow open basket with a painted front panel.
    bike.box(0.57, 0, 0.738, 0.282, 0.338, 0.028, charcoal)
    bike.box(0.703, 0, 0.806, 0.024, 0.315, 0.095, paint)
    for z in (0.775, 0.927):
        for side in (-1, 1):
            bike.box(0.57, side * 0.164, z, 0.285, 0.014, 0.014, charcoal)
            bike.box(0.57 + side * 0.134, 0, z, 0.013, 0.342, 0.014, charcoal)
    for side in (-1, 1):
        for k in range(8):
            detail.box(
                0.44 + 0.037 * k, side * 0.165, 0.747, 0.007, 0.009, 0.18, charcoal
            )
            detail.box(
                0.57 + side * 0.135,
                0.044 * (k - 3.5),
                0.747,
                0.008,
                0.006,
                0.18,
                charcoal,
            )
    bike.rod((-0.33, 0, 0.29), (-0.416, -0.17, 0.01), 0.009, rubber)
    if variant == 3:
        # Rear carrier, battery, insulated top box with reflective tape.
        bike.box(-0.125, 0, 0.37, 0.145, 0.115, 0.275, charcoal, 0.018)
        bike.box(-0.61, 0, 0.722, 0.49, 0.35, 0.045, charcoal)
        for side in (-1, 1):
            for x in (-0.43, -0.78):
                bike.rod(
                    (-0.53, side * 0.075, 0.333),
                    (x, side * 0.135, 0.73),
                    0.012,
                    silver,
                    n=6,
                )
        bike.box(-0.622, 0, 0.758, 0.47, 0.49, 0.41, paint, 0.035, 3)
        bike.box(-0.622, 0, 0.943, 0.474, 0.494, 0.035, white, 0.035, 3)
        bike.box(-0.622, 0, 1.119, 0.483, 0.503, 0.021, charcoal, 0.036, 3)
        bike.box(-0.622, 0, 1.14, 0.495, 0.514, 0.079, paint, 0.04, 3)
        for y in (-0.145, 0.145):
            detail.box(-0.861, y, 1.047, 0.012, 0.043, 0.105, charcoal)
    return bike.mesh(), detail.mesh()


def cycle_parking():
    rubber = material("Tyres", "232426", 0.78)
    bikes = [
        shared_cycle(material("Cycle enamel", color, 0.29, 0.38), rubber, i)
        for i, color in enumerate(["e8ae26", "26a9cc", "69af86", "ec8d14"])
    ]
    rand = random.Random(762)
    paint = Batch("Cycle parking")
    for s in [-1, 1]:
        paint.box(s * 1.32, 0, 0.119, 0.05, 8.1, 0.006, white)
        paint.box(0, s * 4.05, 0.119, 2.69, 0.05, 0.006, white)
    for k in range(1, 10):
        paint.box(-1.15, k * 0.81 - 4.05, 0.119, 0.34, 0.044, 0.006, white)
    lines = paint.mesh()
    # These two strips sit between the parallel plaza walks, beyond the
    # stairs. Keep the whole rack out of the passenger landing and bypass.
    for sx in [-1, 1]:
        for sy in [-1, 1]:
            x, y = 31 * sx, 82 * sy
            place(lines, x, y)
            for k in range(10):
                if rand.random() < 0.16:
                    continue
                pos = (
                    x + rand.uniform(-0.13, 0.13),
                    y + (k - 4.5) * 0.81 + rand.uniform(-0.055, 0.055),
                )
                yaw = rand.uniform(-0.126, 0.126) + (pi if sx < 0 else 0)
                for mesh in (
                    bikes[3] if k == (3 if sy > 0 else 6) else rand.choice(bikes[:3])
                ):
                    place(mesh, *pos, yaw).location.z = 0.11


cycle_parking()


def tree_pit():
    b = Batch("Granite tree pit")
    for s in (-1, 1):
        b.box(s * 0.735, 0, 0.11, 0.13, 1.6, 0.14, cream, 0.025, 3)
        b.box(0, s * 0.735, 0.11, 1.34, 0.13, 0.14, cream, 0.025, 3)
    surface = 0.186
    b.box(0, 0, 0.11, 1.34, 1.34, surface - 0.11, soil)
    stones = Batch("Tree pit gravel")
    for i in range(56):
        a = 2 * pi * i / 56
        r = rng.uniform(0.32, 0.64)
        stones.orb(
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
    return b.mesh(), stones.mesh()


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
        for z in (0.19, 0.50):
            b.rod(
                (x + s * 0.85, y - 0.27, z),
                (x + s * 0.85, y - 0.26, z),
                0.016,
                silver,
                n=6,
            )
    for j in range(5):
        b.box(x, y - 0.215 + j * 0.108, 0.563, 2.1, 0.095, 0.061, wood, 0.015)
    for j in range(3):
        b.box(x, y + 0.161, 0.74 + j * 0.12, 2.1, 0.05, 0.104, wood)


def promenade_beds():
    # Two-sided seat walls with evergreen planting behind each row of slats.
    bed = Batch("Promenade")
    shoots = Batch("Promenade planting")
    leaves = [material("Osmanthus", c, 0.86) for c in ("284332", "486638", "718842")]
    rand = random.Random(491)
    bed.box(0, 0, 0.11, 6.42, 1.71, 0.36, dark, 0.21, 4)
    bed.box(0, 0, 0.44, 6.51, 1.8, 0.09, cream, 0.23, 4)
    bed.box(0, 0, 0.53, 6.12, 1.38, 0.037, soil, 0.15)
    for side in (-1, 1):
        for j in range(4):
            bed.box(
                0, side * (0.612 + 0.092 * j), 0.53, 5.48, 0.086, 0.066, wood, 0.013
            )
        for k in (-2.4, 0, 2.4):
            bed.box(k, side * 0.81, 0.585, 0.062, 0.35, 0.025, charcoal)
    # Small, overlapping sprays define the silhouette in both editions.
    # Only the finest pairs of leaves and flower heads drop out at distance.
    bloom = material("Golden osmanthus", "f6bb58", 0.68)
    for j in range(27):
        x = (j - 13) * 0.213
        h = rand.uniform(0.29, 0.52)
        for branch in range(9):
            angle = branch * math.tau / 9 + rand.uniform(-0.32, 0.32)
            u, v = cos(angle), sin(angle)
            reach = rand.uniform(0.31, 0.49)
            stem = (x, 0.0, 0.544)
            tip = (x + 0.21 * u, v * reach, 0.59 + h * (1 - 0.42 * abs(v)))
            bed.rod(stem, tip, 0.014, patina, 0.007, n=4)
            for k in range(6):
                t = 0.32 + 0.136 * k
                origin = tuple(a + t * (b - a) for a, b in zip(stem, tip, strict=True))
                for side in [-1, 1]:
                    a = angle + side * rand.uniform(0.48, 1.37)
                    run = rand.uniform(0.075, 0.143)
                    dx, dy = run * cos(a), run * sin(a)
                    tx, ty = dx * 0.6, dy * 0.6
                    px, py, z = origin
                    lift = rand.uniform(-0.045, 0.099)
                    hue = leaves[
                        rand.choice((0, 0, 1)) if k < 3 else rand.choice((0, 1, 1, 2))
                    ]
                    # Fold two triangular halves around the midrib.
                    point = (px + dx, py + dy, z + lift)
                    for sign in (-1, 1):
                        edge = (
                            px + tx - sign * dy * 0.31,
                            py + ty + sign * dx * 0.31,
                            z + lift * 0.6 - 0.019,
                        )
                        bed.face(
                            [origin, point, edge]
                            if sign > 0
                            else [origin, edge, point],
                            hue,
                        )
                if k >= 2:
                    spray(
                        shoots,
                        origin,
                        angle + rand.uniform(-0.37, 0.37),
                        0.097,
                        0.028,
                        rand.uniform(0.02, 0.106),
                        rand.choice(leaves),
                    )
            if rand.random() < 0.34:
                for i in range(5):
                    a = i * math.tau / 5
                    shoots.orb(
                        tip[0] + 0.021 * cos(a),
                        tip[1] + 0.021 * sin(a),
                        tip[2] + 0.036,
                        0.014,
                        0.014,
                        0.015,
                        bloom,
                        6,
                    )
    data = bed.mesh(), shoots.mesh()
    for sx in (-1, 1):
        for sy in (-1, 1):
            for x, y, yaw in [
                (31, 103, pi / 2),
                (66, 31, 0),
                (93, 31, 0),
                (117, 31, 0),
            ]:
                for mesh in data:
                    place(mesh, x * sx, y * sy, yaw)


promenade_beds()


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
    for x in (-3.1, 0, 3.1):
        s.box(x, 0.71, 0.11, 0.16, 0.22, 2.98, charcoal)
        s.box(x, 0.71, 0.11, 0.3, 0.34, 0.21, silver)
        s.rod((x, 0.7, 2.55), (x, -0.96, 3.02), 0.05, silver)
    for i, x in enumerate((-1.55, 1.55)):
        seat(s, x, 0.07)
        s.box(x, 0.72, 0.49, 2.96, 0.16, 1.98, charcoal)
        s.box(x, 0.72, 0.62, 2.8, 0.18, 1.72, silver)
        for side in (-1, 1):
            s.face(
                [
                    (x - side * dx, 0.72 + side * 0.1, z)
                    for dx, z in [
                        (-1.36, 0.66),
                        (1.36, 0.66),
                        (1.36, 2.30),
                        (-1.36, 2.30),
                    ]
                ],
                media_wall("Brocade", True) if i else media_wall("River", False),
                [(0, 0), (1, 0), (1, 1), (0, 1)],
            )
        s.box(x, -0.39, 2.965, 2.92, 0.09, 0.06, lit)
    # Recessed fascia and extruded aluminium slats under the canopy.
    for x in (-1.55, 1.55):
        for i in range(7):
            s.box(x, -0.86 + i * 0.22, 2.97, 2.94, 0.065, 0.043, silver)
        s.box(x, -1.106, 2.954, 2.97, 0.012, 0.026, silver)
    sign(
        s,
        "新街口   XINJIEKOU",
        0,
        -1.111,
        3.035,
        1.38,
        0.166,
        bg="#263444",
        fg="#f1f5ef",
    )
    # Sealed roof ribs, end glazing with warning stripes and clamp shoes.
    for i in range(-4, 5):
        s.box(i * 0.756, 0, 3.007, 0.058, 2.04, 0.15, silver)
    for side in (-1, 1):
        x = side * 3.12
        s.box(x, 0.10, 0.33, 0.022, 1.12, 2.55, glass)
        for y in (-0.42, 0.61):
            s.box(x, y, 0.11, 0.095, 0.18, 0.36, charcoal)
            s.box(x, y, 2.71, 0.083, 0.18, 0.3, silver)
        for z in (1.23, 1.34):
            s.box(x, 0.10, z, 0.027, 1.10, 0.042, white)
    s.box(0, 0, 3.03, 7.0, 2.1, 0.095, glass)
    for side in (-1, 1):
        s.box(0, side * 1.04, 2.91, 7.06, 0.12, 0.24, charcoal)
        s.box(side * 3.47, 0, 2.91, 0.13, 2.08, 0.24, charcoal)
    s.box(-3.99, 0.47, 0.11, 1.16, 0.33, 2.68, charcoal, 0.06)
    s.box(-3.99, 0.47, 2.73, 1.3, 0.44, 0.1, silver)
    sign(s, "新街口", -3.99, 0.29, 2.27, 1.08, 0.33, bg="#20499a", fg="#ffffff")
    # Schematic interchange diagram, with no invented line numbers or arrival times.
    s.box(-3.99, 0.295, 0.7, 0.95, 0.04, 1.46, white)
    for j, paint in enumerate((steel, bronze, charcoal)):
        z = 1.92 - j * 0.43
        s.box(-3.99, 0.262, z, 0.78, 0.015, 0.026, paint)
        for k in range(6):
            x = -4.35 + k * 0.144
            s.box(x, 0.247, z, 0.051, 0.026, 0.06, paint)
            s.box(x, 0.257, z - 0.13, 0.024, 0.02, 0.13, paint)
    return b.mesh(), s.mesh()


@cache
def street_plate(name):
    b = Batch("Road name")
    b.rod((0, 0, 0.11), (0, 0, 3.08), 0.063, silver, n=10)
    b.box(0, 0, 0.11, 0.26, 0.26, 0.26, charcoal, 0.03)
    b.box(0, 0, 2.52, 2.22, 0.11, 0.62, white, 0.03)
    for side in (0, pi):
        sign(
            b,
            name,
            0,
            -0.061 * cos(side),
            2.55,
            2.16,
            0.56,
            angle=side,
            fg="#ffffff",
            bg="#174975",
        )
    return b.mesh()


def hedge_bed():
    b = Batch("Granite hedge trough")
    leaves = hedge_material("Privet", "476536")
    b.box(0, 0, 0.11, 4.8, 1.34, 0.31, cream, 0.12, 4)
    b.box(0, 0, 0.41, 4.62, 1.17, 0.06, soil)
    # A continuous clipped core, with outward-growing shoots along both lips.
    b.box(0, 0, 0.47, 4.47, 0.98, 0.39, leaves, 0.2, 4)
    rng = random.Random(147)
    tips = Batch("Hedge shoots")
    shades = [material("Privet leaf", c, 0.86) for c in ("324726", "597035", "859f4f")]
    for j in range(44):
        x = (j - 21.5) * 0.097
        for side in (-1, 1):
            y = rng.uniform(0.14, 0.27) * side
            z = 0.845 + 0.025 * cos(3.7 * x) + rng.uniform(-0.03, 0.028)
            b.orb(x, y, z, 0.21, 0.29, 0.13, leaves, 8)
            for i in range(7):
                a = side * rng.uniform(0, pi)
                base = (x, side * rng.uniform(0.02, 0.51), z + rng.uniform(0.012, 0.09))
                spray(
                    tips,
                    base,
                    a,
                    rng.uniform(0.07, 0.13),
                    0.032,
                    rng.uniform(0.042, 0.125),
                    shades[i % 3],
                )
    return b.mesh(), tips.mesh()


walk_edges = sidewalk_index(view)
pit, gravel = tree_pit()
pole = standard()
bench, bus = furniture()
hedge = hedge_bed()
avenue = random.Random(1912)
walks = sh.union_all(
    [sh.LineString(list(map(xy, path))) for path in view.get("plaza_walks", [])]
)
reserved = blocked.union(walks.buffer(0.95)).union(metro_holes.buffer(1))
sh.prepare(reserved)


def plant(x, y, yaw, major):
    place(pit, x, y, yaw)
    place(gravel, x, y, yaw)
    anchor(
        "tree",
        x,
        y,
        0.186,
        species=avenue.choice([3, 3, 4] if major else [0, 1, 4]),
        yaw=avenue.uniform(0, 2 * pi),
        radius=avenue.uniform(4.65, 5.65) if major else avenue.uniform(3.2, 4.2),
        height=avenue.uniform(13.2, 16.8) if major else avenue.uniform(10, 13),
        tint=avenue.choice(["#d6eab3", "#c3d79a", "#afc6a2", "#e2e4a9"]),
    )


# Continue the avenue along the outside kerb, leaving a sightline to each lobby.
for surface in view["road_surfaces"]:
    if surface["kind"] != "sidewalk" or str(surface["junction_id"]) != square:
        continue
    arc = sh.LineString(list(map(xy, surface["outer_boundary"])))
    for station in (5, 14, arc.length - 14, arc.length - 5):
        a, b = arc.interpolate(station - 2), arc.interpolate(station + 2)
        yaw = math.atan2(b.y - a.y, b.x - a.x)
        point = arc.interpolate(station)
        for setback_m in (2.1, 3.4, 1.6, 4.4):
            offset = math.copysign(setback_m, point.y * cos(yaw) - point.x * sin(yaw))
            x, y = point.x - offset * sin(yaw), point.y + offset * cos(yaw)
            if not reserved.intersects(sh.Point(x, y).buffer(1.3)):
                plant(x, y, yaw, True)
                break


# Local +X follows the kerb. Local -Y points toward the carriageway.
for vertical in (False, True):
    for line in (-165, 0, 165):
        main = line == 0
        for side in (-1, 1):
            yaw = (pi if side < 0 else 0) - (pi / 2 if vertical else 0)

            def at(distance, offset, line=line, side=side, vertical=vertical):
                lateral = line + side * offset
                return (lateral, distance) if vertical else (distance, lateral)

            def setback(t, main=main, side=side, vertical=vertical, at=at):
                if not main:
                    return 14.9
                normal = (side, 0) if vertical else (0, side)
                edge = sidewalk_offset(walk_edges, at(t, 0), normal, 30)
                return edge + 1.45 if edge else 18.4

            for station in range(-238, 239, 28):
                # Keep the pole and its flange clear of the shelter at ±101 m.
                t = (
                    math.copysign(95, station)
                    if main and abs(station) == 98
                    else station
                )
                edge = setback(t)
                x, y = at(t, edge)
                if (main and abs(t) < 46) or blocked.intersects(
                    sh.Point(x, y).buffer(0.8)
                ):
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
            for t in range(-236, 240, 8 if main else 11):
                offset = min(setback(t) + 4.3, 23.6) if main else 19.2
                if not main and side * line > 0:
                    # Leave space for the shop canopies and the busier kerb at the lights.
                    offset = 17.4
                    if abs(t) in range(128, 199):
                        continue
                x, y = at(t, offset)
                # At flared approaches the tree strip narrows beside the walkway.
                approach = main and 54 <= abs(t) <= 126
                narrow = approach and offset - setback(t) < 1.8
                if (main and abs(t) < 46) or (narrow and abs(t) in (68, 100)):
                    continue
                clearance = 1.2 if approach else 2.9
                if blocked.intersects(sh.Point(x, y).buffer(clearance)):
                    continue
                if not reserved.intersects(sh.Point(x, y).buffer(1.2)):
                    plant(x, y, yaw, main)
                if approach and abs(t + 4) not in (96, 104):
                    if narrow and abs(t + 4) not in (56, 80, 88, 112, 120):
                        continue
                    hx, hy = at(t + 4, offset)
                    dx, dy = (0.8, 2.52) if vertical else (2.52, 0.8)
                    if not reserved.intersects(
                        sh.box(hx - dx, hy - dy, hx + dx, hy + dy)
                    ):
                        for part in hedge:
                            place(part, hx, hy, yaw)
            for t in (-134, 134):
                if vertical:
                    name = {
                        -165: "管家桥",
                        0: "中山路" if t > 0 else "中山南路",
                        165: "洪武路",
                    }[line]
                else:
                    name = {
                        -165: "石鼓路",
                        0: "中山东路" if t > 0 else "汉中路",
                        165: "长江路",
                    }[line]
                place(street_plate(name), *at(t, setback(t)), yaw)
            if main:
                for t in [-101, 101]:
                    place(bus, *at(t, setback(t) + 1.15), yaw)
                for t in [-68, 68, -214, 214]:
                    place(bench, *at(t, setback(t) + 0.52), yaw)


def street_bays():
    """One set of recessed windows, reused at the scale of each shop lease."""
    depth = display_material("Shop depth", "shop-depth.jpg", 0.59)
    styles = [
        ("眼 镜", "#213646", silver, depth, (0.505, 0.506, 0.49, 0.485)),
        ("珠 宝", "#782626", gold, depth, (0.005, 0.006, 0.49, 0.487)),
        ("时 装", "#393333", bronze, depth, (0.505, 0.006, 0.49, 0.487)),
        ("咖 啡", "#284239", cream, depth, (0.005, 0.506, 0.49, 0.485)),
        ("商 务 中 心", "#3b3833", bronze, interiors, (0, 0.668, 1, 0.326)),
        ("精品服饰", "#534139", cream, interiors, (0.15, 0.34, 0.7, 0.32)),
        ("美 妆", "#755045", silver, interiors, (0.502, 0.005, 0.49, 0.316)),
        ("皮 具", "#26281f", gold, interiors, (0.005, 0.005, 0.49, 0.316)),
    ]
    bays = []
    for i, (title, color, trim, back, uv) in enumerate(styles):
        b = Batch("Street window")

        def pane(x, y, z, w, h, mat, uv=(0, 0, 1, 1), b=b):
            u, v, du, dv = uv
            b.face(
                [
                    (x + dx * w, y, z + k * h)
                    for dx, k in [(-0.5, 0), (0.5, 0), (0.5, 1), (-0.5, 1)]
                ],
                mat,
                [(u, v), (u + du, v), (u + du, v + dv), (u, v + dv)],
            )

        pane(0, 1.84, 0.18, 6, 3.75, back, uv)
        b.box(0, 0.82, 0.11, 6, 2.16, 0.07, dark)
        b.box(0, 0.82, 3.82, 6, 2.16, 0.09, trim)
        b.box(0, 0.2, 3.78, 5.7, 0.08, 0.04, lit)
        for side in (-1, 1):
            b.box(side * 2.88, 0.8, 0.15, 0.24, 2.16, 4.88, trim)
            b.box(side * 2.88, -0.31, 0.12, 0.27, 0.1, 0.48, charcoal)
            b.box(side * 0.94, 0.01, 0.18, 0.067, 0.12, 3.66, charcoal)
            b.box(side * 0.08, -0.08, 1, 0.032, 0.05, 0.78, gold)
            pane(side * 1.86, 0.04, 0.18, 1.79, 3.58, glass)
            pane(side * 0.46, 0.04, 0.18, 0.89, 2.77, glass)
            if i not in (3, 4):
                b.box(side * 1.86, 0.76, 0.18, 1.73, 1.22, 0.36, trim)
                b.box(side * 1.86, 0.76, 0.53, 1.74, 1.23, 0.04, strip)
        b.box(0, 0.02, 2.92, 5.66, 0.13, 0.066, bronze)
        if i in (2, 5, 6, 7):
            u = (i % 4) * 0.25 + 0.005
            pane(
                1.8 if i % 2 else -1.8,
                0.62,
                0.58,
                1.23,
                2.24,
                retail,
                (u, 0.01, 0.24, 0.48),
            )
        if i == 3:
            # Counter, hanging lights and two stools behind the glass.
            b.box(-1.93, 0.91, 0.18, 1.82, 0.65, 0.96, bronze)
            b.box(-1.93, 0.91, 1.13, 1.9, 0.76, 0.058, cream)
            for x in (-2.41, -1.54, 1.55, 2.4):
                b.rod((x, 0.78, 3.84), (x, 0.78, 2.76), 0.014, charcoal, n=5)
                b.rod((x, 0.78, 2.59), (x, 0.78, 2.78), 0.18, bronze, 0.06, n=10)
                b.rod((x, 0.78, 2.57), (x, 0.78, 2.6), 0.143, lit, n=10)
                if x > 0:
                    b.rod((x, 0.86, 0.17), (x, 0.86, 0.83), 0.045, charcoal, n=6)
                    b.rod((x, 0.86, 0.81), (x, 0.86, 0.89), 0.206, wood, n=12)
        elif i in (0, 1):
            for x in (-1.88, 1.88):
                b.box(x, 0.81, 0.56, 1.47, 0.76, 0.48, glass)
                for k in range(5):
                    b.box(
                        x + 0.26 * (k - 2),
                        0.78,
                        0.58,
                        0.18,
                        0.19,
                        0.074,
                        bronze if k % 2 else cream,
                    )
                b.box(x, 0.81, 1.04, 1.5, 0.8, 0.028, silver)
        b.box(0, 0.4, 3.88, 6, 1.35, 1.14, dark if i % 2 else charcoal)
        sign(b, title, 0, -0.286, 3.94, 5.44, 0.94, bg=color)
        b.box(0, -0.68, 5.04, 6, 1.48, 0.085, glass)
        b.box(0, -1.42, 5, 6, 0.076, 0.16, trim)
        b.box(0, -1.38, 4.98, 5.88, 0.03, 0.027, strip)
        for x in [-2.6, 2.6]:
            b.rod((x, 0, 6.15), (x, -1.4, 5.08), 0.022, silver, n=6)
        bays.append(b.mesh())
    return bays


def commercial_block(x, y, w, d, height, index):
    # Keep the upper floors on the parcel line. Recess only the ground
    # floor, so the display wall remains visible through each pane.
    b = Batch("Shopping street")
    wall = [shops, steel, jade, sky][index % 4]
    trim = [cream, silver, white, bronze][index % 4]
    b.box(x, y, 0.11, w - 4, d - 4, 5.1, charcoal, 4)
    b.slab(rect(x, y, w, d, 6), 5.07, height, wall, (25, 32))
    b.box(x, y, height, w + 0.42, d + 0.42, 0.47, trim, 6)
    b.box(x, y, height + 0.46, w - 1, d - 1, 0.34, charcoal, 6)
    for z in range(5, height, 4):
        b.box(x, y, z + 0.15, w + 0.28, d + 0.28, 0.35, trim, 6)
        b.box(x, y, z + 0.5, w + 0.18, d + 0.18, 0.095, charcoal, 6)
    shop = index
    for ax, ay, yaw, length, count in frontages(x, y, w, d):
        dx, dy = length * cos(yaw), length * sin(yaw)
        for k in range(count):
            u = (k + 0.5) / count
            shop = (shop + 1) % len(bays)
            place(
                bays[shop],
                ax + u * dx,
                ay + u * dy,
                yaw,
                (length / count / 6, 1, 1),
            )
        if count == 1:
            # A projecting metal frame at the corner, with the screen
            # set behind the reveals so a passing observer sees its depth.
            def panel(t, offset, z, dx=dx, dy=dy, ax=ax, ay=ay, length=length):
                return (
                    ax + t * dx + offset * dy / length,
                    ay + t * dy - offset * dx / length,
                    z,
                )

            for t in (0.08, 0.92):
                b.slab(
                    [
                        panel(t + u, v, 0)[:2]
                        for u, v in [(-0.02, 0.61), (0.02, 0.61), (0.02, 0), (-0.02, 0)]
                    ],
                    5.56,
                    height - 0.34,
                    trim,
                )
            if index % 3 == 1:
                u = 0.004 + 0.25 * (index % 4)
                b.face(
                    [
                        panel(t, 0.29, z)
                        for t, z in [
                            (0.1, 5.8),
                            (0.9, 5.8),
                            (0.9, height - 0.44),
                            (0.1, height - 0.44),
                        ]
                    ],
                    retail,
                    [(u, 0.01), (u + 0.24, 0.01), (u + 0.24, 0.49), (u, 0.49)],
                )
            else:
                for k in range(13):
                    t = 0.13 + 0.061 * k
                    b.slab(
                        [
                            panel(t + u, v, 0)[:2]
                            for u, v in [
                                (-0.005, 0.48),
                                (0.005, 0.48),
                                (0.005, 0.19),
                                (-0.005, 0.19),
                            ]
                        ],
                        5.56,
                        height - 0.34,
                        trim,
                    )
        for k in range(count * 2):
            u = k / (count * 2)
            b.box(
                ax + u * dx,
                ay + u * dy,
                5.14,
                0.37,
                0.37,
                height - 5.14,
                trim,
            )
    place(b.mesh())


bays = street_bays()
for x, y, w, d, height, index, office in blocks():
    commercial_block(x, y, w, d, height, index)
    if office:
        tower(
            "Business centre",
            x,
            y,
            37,
            38,
            height,
            rng.randint(65, 124),
            rng.choice([steel, sky, jade]),
        )
    else:
        b = Batch("Setback")
        b.box(x, y, height + 0.8, w - 8, d - 8, 4.8, sky if w > d else shops, 4)
        b.box(x, y, height + 5.6, w - 7, d - 7, 0.45, cream, 4)
        b.box(x, y, height + 6, 9, 9, 2.6, roof)
        place(b.mesh())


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


# Beyond the protected 300 m sight lines, stagger successive distant
# blocks across the horizon. No extra driveable lane or false intersection.
distant = random.Random(335)
for side in (-1, 1):
    for axis in (0, 1):
        for street in (-165, 0, 165):
            for i in range(-2, 3):
                depth = side * (
                    distant.uniform(578, 613) if i % 2 else distant.uniform(685, 780)
                )
                lateral = street + 32 * i + distant.uniform(-3, 3)
                pos = (depth, lateral) if axis else (lateral, depth)
                place(
                    distant.choice(skyline),
                    *pos,
                    scale=(
                        distant.uniform(0.68, 1.1),
                        distant.uniform(0.72, 1.08),
                        distant.uniform(0.24, 0.66)
                        if i % 2
                        else distant.uniform(0.7, 1.35),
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
bake_sky_visibility(bpy.context.scene, span=560)
channel_gardens()
# Blender groups repeated children of a common parent into EXT_mesh_gpu_instancing.
# Keep dense fixtures in street-sized batches for camera and shadow culling.
bpy.context.scene["movaraStaticInstances"] = True
bpy.context.scene["movaraGround"] = {
    "level": 0.0,
    "cuts": [list(hole.bounds) for hole in metro_holes.geoms],
}
groups = {}
for obj in list(bpy.context.scene.objects):
    if obj.data and obj.data.users > 1:
        group = "Street furniture and skyline"
        if obj.data in (pit, pole):
            x, y = obj.location.xy
            group = f"Street {round(x / 165)} {round(y / 165)}"
        if obj.data.name.startswith("Shop fittings"):
            group = "Retail interiors"
        if obj.data.name.startswith("Promenade planting"):
            group = "New leaves"
        if obj.data.name.startswith("Cycle hardware"):
            group = "Cycle hardware"
        if obj.data == gravel:
            group = "Tree pit gravel"
        if obj.data.name.startswith("Parterre"):
            group = "Flower heads"
        if obj.data.name.startswith("Hedge shoots"):
            group = "New leaves"
        if group not in groups:
            groups[group] = bpy.data.objects.new(group, None)
            size = {
                "Retail interiors": 0.18,
                "Tree pit gravel": 0.045,
                "Flower heads": 0.14,
                "New leaves": 0.09,
                "Cycle hardware": 0.065,
            }.get(group)
            if size:
                groups[group]["movaraDetail"] = size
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
# Keep the last valid scene until both export and compression succeed.
subprocess.run(
    ["bun", ROOT / "scripts/compress_models.mjs", CACHE / OUT.name], check=True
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
