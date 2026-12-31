"""Minimal indexed GLB builder for Movara actors. +X forward, Y up, +Z right.

Rigid nodes carry their pivots in metres. Primitives with the same material
and parent share a mesh. Surface patches smooth internally and meet at seams.
"""

from __future__ import annotations

import json
import os
from collections import defaultdict
from contextlib import contextmanager
from functools import lru_cache
from io import BytesIO
from math import cos, pi, sin
from pathlib import Path
from struct import pack

import numpy as np
from PIL import Image, ImageDraw, ImageFont

OUT = Path(__file__).resolve().parents[2] / 'app/public/assets/vehicles'
FONT = os.getenv('SUZHOU_FONT', '/usr/share/fonts/truetype/wqy/wqy-zenhei.ttc')
LATIN = os.getenv('MOVARA_LATIN_FONT', '/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf')


@lru_cache(None)
def rgb(code):
    c = np.frombuffer(bytes.fromhex(code.removeprefix('#')), dtype='u1') / 255.0
    return np.where(c < 0.04045, c / 12.92, ((c + 0.055) / 1.055) ** 2.4).tolist()


def mix(a, b, t):
    return a + (b - a) * t


def label(name, bg, fg='ffffff', size=54, latin=False, w=None):
    font = ImageFont.truetype(LATIN if latin else FONT, size)
    x, y, a, b = font.getbbox(name)
    im = Image.new('RGBA', (w or a - x + 14, b - y + 12), ('#' + bg) if bg else (0, 0, 0, 0))
    ImageDraw.Draw(im).text(((im.width - x - a) / 2, 6 - y), name, font=font, fill='#' + fg)
    return im


def angular(n):
    return np.linspace(0, 2 * pi, n + 1)


class Model:
    def __init__(self, name, dims, *, detail=False):
        self.detail = detail
        self.name = name
        self.size = dims
        self.node = None
        self.parts = defaultdict(lambda: defaultdict(list))
        self.nodes = {}
        self.images = {}
        self.lenses = {}
        self.materials = {}
        self.aliases = {}
        self.material('paint', 'e4e9ec', 0.32, 0.32)
        self.material('MI_Glass', '283744', 0.19, 0.1, alpha=0.36)
        self.material('Alloy', 'd7dadd', 0.23, 0.66)
        self.material('Mirror', '7a99a9', 0.15, 0.67)
        self.material('Satin', '414953', 0.31, 0.5)
        self.material('Tire', '171a1e', 0.78)
        self.material('DarkGlass', '172431', 0.23, 0.38)
        self.material('Gasket', '101417', 0.56)
        self.material('Cabin', '21262d', 0.75)
        self.material('Chrome', 'eff2f5', 0.17, 0.76)
        self.material('PCB', '2c343f', 0.29, 0.21)
        self.material('RedLens', '94111d', 0.21, 0.22)
        self.material('Lens', 'bccdd5', 0.19, 0.32)
        self.material('DRL', 'ecf6ff', 0.22, emission=0.75)

    def material(self, key, color='ffffff', rough=0.48, metal=0.0, alpha=1.0, emission=0.0):
        attrs = {'baseColorFactor': rgb(color) + [alpha], 'metallicFactor': metal, 'roughnessFactor': rough}
        data = {'name': key, 'pbrMetallicRoughness': attrs, 'doubleSided': True}
        if emission:
            data['emissiveFactor'] = [v * emission for v in rgb(color)]
        if alpha < 1:
            data.update(alphaMode='BLEND')
        self.materials[key] = data

    def texture(self, key, im, emission=0.0):
        self.material(key, emission=emission)
        if im.mode == 'RGBA':
            self.materials[key].update(alphaMode='MASK', alphaCutoff=0.5)
        index = len(self.images)
        assert key not in self.images
        self.images[key] = im
        self.materials[key]['pbrMetallicRoughness']['baseColorTexture'] = {'index': index}
        if emission:
            self.materials[key]['emissiveTexture'] = {'index': index}
        return key

    def anchor(self, name, p, **extras):
        self.nodes[name] = {'name': name, 'translation': list(p), 'extras': extras}

    @contextmanager
    def joint(self, name, p, **data):
        assert name not in self.nodes
        prev = self.node
        self.node = name
        self.anchor(name, p, **data)
        try:
            yield
        finally:
            self.node = prev

    def lens(self, name, mat, grid, normal):
        # fitCar uses a single, untransformed lens mesh per channel.
        self.lenses[name] = mat
        self.grid(grid, mat, normal, part=name)

    def form(self, points):
        return points

    def grid(self, rows, mat, normal=None, *, part=None, tex=None):
        """Mesh a rectangular grid. The first row is the top of the UV image."""
        a = self.form(np.array(rows, dtype=float))
        m, n, _ = a.shape
        assert m >= 2 and n >= 2 and a.shape[2] == 3
        k = (np.arange(m - 1)[:, None] * n + np.arange(n - 1)).ravel()
        f = np.vstack([np.stack([k, k + 1, k + n + 1], 1), np.stack([k, k + n + 1, k + n], 1)])
        pts = a.reshape(-1, 3)
        q = pts[f]
        cr = np.cross(q[:, 1] - q[:, 0], q[:, 2] - q[:, 0])
        valid = np.sum(cr**2, axis=1) > 1e-19
        if not valid.any():
            return
        f = f[valid]
        cr = cr[valid]
        if normal is not None and np.dot(cr.sum(axis=0), normal) < 0:
            f = f[:, ::-1]
            cr = -cr
        normals = np.zeros_like(pts)
        for j in range(3):
            np.add.at(normals, f[:, j], cr)
        if self.detail and n > 4 and np.allclose(a[:, 0], a[:, -1], atol=1e-8, rtol=0):
            # A circular strip needs two UV endpoints but one shading normal.
            ring = normals.reshape((m, n, 3))
            ring[:, 0] += ring[:, -1]
            ring[:, -1] = ring[:, 0]
        lengths = np.linalg.norm(normals, axis=1)
        normals[lengths < 1e-11] = (0, 1, 0)
        normals /= np.linalg.norm(normals, axis=1)[:, None]
        uv = None
        if mat in self.images:
            uv = (
                np.array(tex).reshape(-1, 2)
                if tex is not None
                else np.stack(np.meshgrid(np.linspace(0, 1, n), np.linspace(0, 1, m)), axis=-1).reshape(
                    -1, 2
                )
            )
        if mat not in self.materials:
            self.material(mat, mat)
        self.parts[part or self.node][mat].append((pts, normals, f, uv))

    def panel(self, mat, a, b, c, d, normal=None):
        self.grid([[a, b], [d, c]], mat, normal)

    def box(self, mat, center, size, rz=0.0, ry=0.0, rx=0.0, bevel=0.0):
        c = np.asarray(center)
        w, h, d = np.array(size) * 0.5
        ax = np.array([cos(rz), sin(rz), 0])
        ay = np.array([-sin(rz), cos(rz), 0])
        az = np.array([0, 0, 1])
        ax, az = ax * cos(ry) - az * sin(ry), ax * sin(ry) + az * cos(ry)
        ay, az = ay * cos(rx) + az * sin(rx), -ay * sin(rx) + az * cos(rx)
        if bevel:
            radius = min(w, h, d, bevel)
            pp = [
                (w - radius, h),
                (w, h - radius),
                (w, -h + radius),
                (w - radius, -h),
                (-w + radius, -h),
                (-w, -h + radius),
                (-w, h - radius),
                (-w + radius, h),
            ]
            walls = [[c + x * ax + y * ay + z * az for x, y in pp + [pp[0]]] for z in (-d, d)]
            self.grid(walls, mat, (0, 1, 0))
            for s, row in zip((-1, 1), walls):
                self.grid([row, [c + d * s * az] * len(row)], mat, s * az)
            return
        self.block(mat, c, ax * w, ay * h, az * d)

    def block(self, mat, c, u, v, w):
        axes = np.array([u, v, w])
        for i, a in enumerate(axes):
            b = axes[(i + 1) % 3]
            d = axes[(i + 2) % 3]
            for s in (-1, 1):
                p = c + a * s
                self.panel(mat, p - b - d, p + b - d, p + b + d, p - b + d, s * a)

    def beam(self, mat, a, b, width, depth=None):
        a, b = np.array(a), np.array(b)
        u = (b - a) / 2
        if np.linalg.norm(u) < 1e-6:
            return
        v = np.cross(u, [0.0, 0.0, 1.0])
        if np.linalg.norm(v) < 0.0001:
            v = np.cross(u, [0.0, 1.0, 0.0])
        v /= np.linalg.norm(v)
        w = np.cross(u / np.linalg.norm(u), v)
        self.block(mat, (a + b) / 2, u, v * width / 2, w * (depth or width) / 2)

    def pipe(self, mat, points, r, n=6):
        pts = np.asarray(points)
        rows = []
        for i, p in enumerate(pts):
            axis = pts[min(i + 1, len(pts) - 1)] - pts[max(0, i - 1)]
            axis = axis / max(np.linalg.norm(axis), 1e-9)
            if i == 0:
                V = np.eye(3)[np.argmin(np.abs(axis))]
            U = np.cross(axis, V)
            U /= max(np.linalg.norm(U), 1e-9)
            V = np.cross(U, axis)
            rows.append([p + r * (U * cos(a) + V * sin(a)) for a in angular(n)])
        self.grid(rows, mat)

    def barrel(self, mat, x, y, z, profile, n=20):
        # Pairs of radius and distance along Z, in outline order.
        self.grid([[(x + r * cos(a), y + r * sin(a), z + w) for a in angular(n)] for r, w in profile], mat)

    def oval(self, mat, center, radii, n=12):
        if self.detail and n >= 12:
            n = 24
        c = np.array(center)
        self.grid(
            [
                [c + np.array([cos(a) * cos(b), sin(b), sin(a) * cos(b)]) * radii for a in angular(n)]
                for b in np.linspace(pi / 2, -pi / 2, n // 2 + 1)
            ],
            mat,
        )

    def pack_trim(self):
        """A single PBR draw per rigid part for chrome, rubber and interior trim.

        Every vertex of a face references the same texel. Keep glass, logos,
        lamps, the registration and user-selectable paint independent.
        """
        palette = {}
        for what, group in self.parts.items():
            if what in self.lenses:
                continue
            for key in group:
                mat = self.materials[key]
                if key == 'paint' or key in self.images or 'emissiveFactor' in mat or 'alphaMode' in mat:
                    continue
                palette[key] = mat['pbrMetallicRoughness']
        if not palette:
            return
        count = len(palette)
        colour = Image.new('RGB', (count, 1))
        surface = Image.new('RGB', (count, 1))
        u = {}

        def srgb(v):
            c = 12.92 * v if v <= 0.0031308 else 1.055 * v ** (1 / 2.4) - 0.055
            return round(255 * c)

        for i, (name, material) in enumerate(palette.items()):
            u[name] = (i + 0.5) / count
            colour.putpixel((i, 0), tuple(map(srgb, material['baseColorFactor'][:3])))
            rough = round(255 * material['roughnessFactor'])
            metal = round(255 * material['metallicFactor'])
            surface.putpixel((i, 0), (255, rough, metal))
        trim = self.texture('Trim', colour)
        pbr = self.materials[trim]['pbrMetallicRoughness']
        pbr.update(
            metallicFactor=1, roughnessFactor=1, metallicRoughnessTexture={'index': len(self.images)}
        )
        self.images['TrimSurface'] = surface
        for what, group in self.parts.items():
            if what in self.lenses:
                continue
            for name in list(group):
                if name not in palette:
                    continue
                for pos, norms, faces, _ in group.pop(name):
                    coords = np.broadcast_to((u[name], 0.5), (len(pos), 2))
                    group[trim].append((pos, norms, faces, coords))

    def export(self, root=OUT, *, livery=None):
        self.pack_trim()
        folder = root / 'detail' if self.detail else root
        folder.mkdir(parents=True, exist_ok=True)
        data = bytearray()
        info = {
            'asset': {'version': '2.0', 'generator': 'Movara / vehicle workshop'},
            'scene': 0,
            'scenes': [
                {
                    'nodes': [],
                    'extras': {
                        'movaraVehicle': {
                            'version': 1,
                            'model': self.name,
                            'length': self.size[0],
                            'width': self.size[1],
                            'height': self.size[2],
                            'wheelbase': self.size[3],
                            **({'livery': livery} if livery else {}),
                        }
                    },
                }
            ],
            'nodes': [],
            'meshes': [],
            'materials': [],
            'bufferViews': [],
            'accessors': [],
        }

        def section(raw):
            while len(data) % 4:
                data.append(0)
            info['bufferViews'].append({'buffer': 0, 'byteOffset': len(data), 'byteLength': len(raw)})
            data.extend(raw)
            return len(info['bufferViews']) - 1

        if self.images:
            info.update(images=[], textures=[])
            for key, im in self.images.items():
                mem = BytesIO()
                im.save(mem, 'PNG', optimize=True)
                idx = section(mem.getvalue())
                texture = {'source': len(info['images'])}
                if key in ('Trim', 'TrimSurface'):
                    info['samplers'] = [{'magFilter': 9728, 'minFilter': 9728}]
                    texture['sampler'] = 0
                info['textures'].append(texture)
                info['images'].append({'name': key, 'mimeType': 'image/png', 'bufferView': idx})

        def accessor(array, kind, *, normalized=False):
            index = kind == 'SCALAR'
            small = index and array.max() < 65535
            if normalized:
                array = np.rint(array * 65535)
                small = True
            buf = array.astype('<H' if small else '<I' if index else '<f')
            g = {
                'bufferView': section(buf.tobytes()),
                'componentType': 5123 if small else 5125 if index else 5126,
                'type': kind,
                'count': len(buf),
            }
            if not index:
                g.update(min=buf.min(axis=0).tolist(), max=buf.max(axis=0).tolist())
            if normalized:
                g['normalized'] = True
            info['accessors'].append(g)
            return len(info['accessors']) - 1

        def node(d, parent=None):
            i = len(info['nodes'])
            info['nodes'].append(d)
            if parent is None:
                info['scenes'][0]['nodes'].append(i)
            else:
                parent.setdefault('children', []).append(i)

        made = {}
        mats = {}
        triangles = 0
        for what, materials in self.parts.items():
            joint = self.nodes.get(what)
            origin = joint['translation'] if joint else (0, 0, 0)
            if joint:
                node(joint)
            for mat, parts in materials.items():
                pts, norms, faces, uv = zip(*parts)
                pos = np.vstack(pts) - origin
                indices = np.concatenate(
                    [f.ravel() + o for f, o in zip(faces, np.cumsum([0] + [len(p) for p in pts]))]
                )
                triangles += len(indices) // 3
                attrs = {'POSITION': accessor(pos, 'VEC3'), 'NORMAL': accessor(np.vstack(norms), 'VEC3')}
                if mat in self.images:
                    attrs['TEXCOORD_0'] = accessor(np.vstack(uv), 'VEC2', normalized=mat == 'Trim')
                if mat not in mats:
                    mats[mat] = len(mats)
                    info['materials'].append(self.materials[mat])
                primitive = {
                    'attributes': attrs,
                    'indices': accessor(indices, 'SCALAR'),
                    'material': mats[mat],
                }
                idx = len(info['meshes'])
                name = what if what in self.lenses else (what or 'Body') + '_' + mat
                info['meshes'].append({'name': name, 'primitives': [primitive]})
                node({'mesh': idx, 'name': name}, joint)
                made.setdefault(what, []).append((idx, mat))
        for name, joint in self.nodes.items():
            if name not in self.parts:
                node(joint)
                if name in self.aliases:
                    for idx, mat in made[self.aliases[name]]:
                        node({'name': name + '_' + mat, 'mesh': idx}, joint)
        while len(data) % 4:
            data.append(0)
        info['buffers'] = [{'byteLength': len(data)}]
        code = json.dumps(info, separators=(',', ':'), ensure_ascii=False, allow_nan=False).encode()
        code += b' ' * (-len(code) % 4)
        path = folder / (self.name + '.glb')
        path.write_bytes(
            pack('<4sIIII', b'glTF', 2, 28 + len(code) + len(data), len(code), 0x4E4F534A)
            + code
            + pack('<II', len(data), 0x004E4942)
            + data
        )
        print(
            f'{self.name:12} {triangles:6} faces {len(info["nodes"]):3} nodes {path.stat().st_size // 1024:5} KiB'
        )
