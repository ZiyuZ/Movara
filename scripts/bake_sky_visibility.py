"""Bake directional sky occlusion for a Z-up Blender scene exported as Y-up glTF."""

import base64
import math
import zlib

from mathutils import Vector
from mathutils.bvhtree import BVHTree


def _occluders(scene):
    verts, faces = [], []
    crowns, leaves = [], []
    for obj in scene.objects:
        if obj.get("movara") == "tree":
            # The browser supplies the detailed foliage. Use a porous crown
            # envelope here so both LODs see the same diffuse skylight.
            x, y, z = obj.matrix_world.translation
            r, height = obj["radius"], obj["height"]
            base = len(crowns)
            for h, scale in [(0.36, 0.45), (0.63, 0.92), (0.88, 0.64), (1, 0.12)]:
                for i in range(8):
                    a = math.tau * i / 8
                    crowns.append(
                        (
                            x + r * scale * math.cos(a),
                            y + r * scale * math.sin(a),
                            z + h * height,
                        )
                    )
            for k in range(base, base + 24, 8):
                for i in range(8):
                    j = (i + 1) % 8
                    leaves.append((k + i, k + j, k + j + 8, k + i + 8))
            leaves.extend(
                [tuple(range(base, base + 8)), tuple(range(base + 24, base + 32))]
            )
        elif obj.type == "MESH" and max(obj.dimensions) >= 2:
            matrix = obj.matrix_world
            if max((matrix @ Vector(p)).z for p in obj.bound_box) < 1.5:
                continue
            mesh = obj.data
            base = len(verts)
            verts.extend(matrix @ v.co for v in mesh.vertices)
            faces.extend(tuple(base + i for i in f.vertices) for f in mesh.polygons)
    return BVHTree.FromPolygons(verts, faces), BVHTree.FromPolygons(
        crowns, leaves
    ) if crowns else None


def bake_sky_visibility(scene, *, span, size=224, levels=6, spacing=5.0, ground=0.0):
    """Sample cosine-weighted hemispheres. RGBA sectors point E, S, W, N."""
    walls, trees = _occluders(scene)
    rays = []
    samples = 8
    for sector in range(4):
        for i in range(samples):
            # Stratified elevation, permuted azimuth. In Blender +Y is north.
            az = (sector + (((i * 5) % samples + 0.5) / samples - 0.5)) * math.pi / 2
            h = (i + 0.5) / samples
            r = math.sqrt(1 - h)
            rays.append(Vector((r * math.cos(az), -r * math.sin(az), math.sqrt(h))))
    field = bytearray()
    grid = [(i + 0.5 - size / 2) * span / size for i in range(size)]
    for level in range(levels):
        height = ground + 1.5 + level * spacing
        for y in reversed(grid):
            for x in grid:
                origin = Vector((x, y, height))
                blocked = 0
                for i, direction in enumerate(rays):
                    if walls.ray_cast(origin, direction, 180)[0] is not None:
                        blocked += 1
                    elif (
                        trees
                        and height < 30
                        and trees.ray_cast(origin, direction, 55)[0] is not None
                    ):
                        blocked += 0.58
                    if (i + 1) % samples == 0:
                        field.append(round(255 * blocked / samples))
                        blocked = 0
        print("Sky visibility", level + 1, "/", levels, flush=True)
    scene["movaraSky"] = {
        "span": span,
        "size": size,
        "levels": levels,
        "spacing": spacing,
        "ground": ground,
        "deflate": base64.b64encode(zlib.compress(field, 9)).decode("ascii"),
    }
