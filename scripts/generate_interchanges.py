"""Rebuild assets/maps/Interchanges.xodr with uv run scripts/generate_interchanges.py.

Distances are metres. The local +x axis follows the carriageway, with
right-hand traffic on negative lane IDs. Angles are in radians.
"""

import math
import xml.etree.ElementTree as ET
from itertools import pairwise
from pathlib import Path

PI = math.pi
HEIGHT, HALF, WIDTH = 6.5, 2.0, 3.6
OUT = HALF + 2 * WIDTH  # Reference line of the outermost lane
D, C = -500.0, 500.0
NORTH, BEND = 800.0, 145.0
TANGENT = C - BEND
STEM = 5.0
TURN = 220.0
RING = 46.0
FORK = 302.0
LOOP, OUTER = 42.0, 296.0
INNER_S = LOOP + OUT
OUTER_S = OUTER + OUT
root = ET.Element("OpenDRIVE")
ET.SubElement(root, "header", revMajor="1", revMinor="9", name="Interchange Circuit")
roads = {}
junctions = {}


def fmt(v):
    if isinstance(v, float):
        return f"{v:.13f}".rstrip("0").rstrip(".") if abs(v) > 1.0e-11 else "0"
    return str(v)


def element(parent, tag, **kw):
    return ET.SubElement(parent, tag, {k: fmt(v) for k, v in kw.items()})


def rotate(q, x, y):
    return [(x, y), (-y, x), (-x, -y), (y, -x)][q % 4]


def road(
    i,
    name,
    origin,
    q,
    xy,
    heading,
    parts,
    jin,
    jout,
    *,
    n=1,
    speed=50,
    bridge=None,
    profile=(),
    overlap=(0, 0),
    stop=False,
    via=None,
):
    length = sum(distance for distance, k in parts)
    assert i not in roads
    roads[i] = r = element(
        root,
        "road",
        name=name,
        length=length,
        id=i,
        junction=via[0] if via else -1,
        rule="RHT",
    )
    links = element(r, "link")
    for tag, j in [("predecessor", jin), ("successor", jout)]:
        if via:
            rid, _ = via[1 if tag == "predecessor" else 2]
            contact = "end" if tag == "predecessor" else "start"
            element(links, tag, elementType="road", elementId=rid, contactPoint=contact)
        elif j is not None:
            element(links, tag, elementType="junction", elementId=j)
    element(
        element(
            r, "type", s=0, type="motorway" if n == 3 and not 50 <= i <= 55 else "rural"
        ),
        "speed",
        max=speed,
        unit="km/h",
    )
    plan = element(r, "planView")
    x, y = rotate(q, *xy)
    x += origin
    h = heading + q * PI / 2
    s = 0
    for distance, k in parts:
        g = element(plan, "geometry", s=s, x=x, y=y, hdg=h, length=distance)
        if k:
            element(g, "arc", curvature=k)
            x += (math.sin(h + k * distance) - math.sin(h)) / k
            y += (math.cos(h) - math.cos(h + k * distance)) / k
        else:
            element(g, "line")
            x += math.cos(h) * distance
            y += math.sin(h) * distance
        h += k * distance
        s += distance
    if profile:
        # OpenDRIVE extends the last polynomial to the road end. End a slope with a flat record.
        if profile[-1][0] < length - 1e-6:
            profile = [*profile, (length, profile[-1][1])]
        ep = element(r, "elevationProfile")
        for (a, z), (b, end) in pairwise(profile):
            length_s = b - a
            element(
                ep,
                "elevation",
                s=a,
                a=z,
                b=0,
                c=3 * (end - z) / length_s**2,
                d=-2 * (end - z) / length_s**3,
            )
    ls = element(element(r, "lanes", layer="permanent"), "laneSection", s=0)

    def mark(strip, s, kind, color="white"):
        element(
            strip,
            "roadMark",
            sOffset=s,
            type=kind,
            weight="standard",
            color=color,
            width=0.15,
        )

    def edge(strip, windows):
        a, b = windows
        if a:
            mark(strip, 0, "none")
        mark(strip, a, "solid")
        if b:
            mark(strip, length - b, "none")

    def lane(side, lid):
        strip = element(side, "lane", id=lid, type="driving")
        if via:
            links = element(strip, "link")
            element(links, "predecessor", id=via[1][1])
            element(links, "successor", id=via[2][1])
        element(strip, "width", sOffset=0, a=WIDTH, b=0, c=0, d=0)
        return strip

    center = element(element(ls, "center"), "lane", id=0, type="none")
    if n == 3:
        mark(center, 0, "solid", "yellow")
    elif not via:
        edge(center, overlap)
    right = element(ls, "right")
    for j in range(1, n + 1):
        strip = lane(right, -j)
        if via:
            continue
        if j < n:
            mark(strip, 0, "broken")
        elif n == 3:
            edge(strip, overlap)
        else:
            mark(strip, 0, "solid")
    if bridge is not None:
        site, station = bridge
        element(
            element(r, "objects"),
            "bridge",
            id=700 + i,
            name=site + " interchange",
            s=station - 24,
            length=48,
            type="concrete",
        )
    if stop:
        element(
            element(r, "objects"),
            "object",
            id=600 + i,
            type="roadMark",
            name="StopLine",
            s=length - 1,
            t=-WIDTH / 2,
            zOffset=0,
            hdg=PI / 2,
            length=WIDTH,
            width=0.35,
        )
        sig = element(
            element(r, "signals"),
            "signal",
            s=length - 1,
            t=-4.4,
            id=500 + i,
            name="Ramp stop",
            type="206",
            subtype="-1",
            country="DE",
            orientation="+",
            zOffset=2,
            dynamic="no",
        )
        element(sig, "validity", fromLane=-1, toLane=-1)
        element(
            sig, "reference", elementType="object", elementId=600 + i, type="stopLine"
        )
        element(element(sig, "semantics"), "priority", type="stop")


def arc(radius, angle=-PI / 2):
    return (radius * abs(angle), math.copysign(1 / radius, angle))


def connection(j, name, src, dst, pairs, direct=True):
    if j not in junctions:
        junctions[j] = ET.Element(
            "junction", id=str(j), name=name, type="direct" if direct else "default"
        )
    el = junctions[j]
    attr = "linkedRoad" if direct else "connectingRoad"
    c = element(
        el,
        "connection",
        id=len(el),
        incomingRoad=src,
        contactPoint="start",
        **{attr: dst},
    )
    for a, b, shared in pairs:
        element(
            c,
            "laneLink",
            **{"from": a, "to": b},
            **({"overlapZone": shared} if shared else {}),
        )


def branch(j, name, src, dst, ramp, shared):
    """Match each through lane. Only the outer lane branches or merges."""
    connection(j, name, src, dst, [(-1, -1, 0), (-2, -2, 0), (-3, -3, shared)])
    if ramp > 0:
        connection(j, name, src, ramp, [(-3, -1, shared)])
    else:
        connection(j, name, -ramp, dst, [(-1, -3, shared)])


def mainlines():
    # Each entry describes the next direct fork/merge on one carriageway, in travel order.
    # Positive ramp IDs diverge, negative IDs converge.
    for q, base in enumerate([10, 30, 20, 40]):
        label = "ENWS"[q]
        clover_x = [C, 0, -C, 0][q]
        diamond_x = [D, None, -D, None][q]
        events = []
        if diamond_x is not None:
            events.extend(
                [(diamond_x - 300, 61 + q, 40), (diamond_x + 300, -(62 + q), 40)]
            )
        events.extend(
            [
                (clover_x - OUTER_S, 211 + q, 47),
                (clover_x - INNER_S, -(201 + (q - 1) % 4), 18),
                (clover_x + INNER_S, 201 + q, 18),
                (clover_x + OUTER_S, -(211 + (q + 1) % 4), 47),
            ]
        )
        limit = 975 if q % 2 == 0 else 490
        events.sort()
        cuts = [(-limit, None, 0, 0)]
        for index, (x, ramp, shared) in enumerate(events):
            j = 1000 + q * 10 + index
            title = (
                ("Diamond" if abs(ramp) < 100 else "Clover")
                + " "
                + label
                + (" exit " if ramp > 0 else " merge ")
                + str(abs(ramp))
            )
            cuts.append((x, j, ramp, shared))
            branch(j, title, base + index, base + index + 1, ramp, shared)
        for i, ((a, j, rin, si), (b, k, rout, so)) in enumerate(
            pairwise(cuts + [(limit, None, 0, 0)])
        ):
            length = b - a
            name = "Expressway " + label + " " + str(i + 1)
            profile = []
            bridge = None
            if q % 2 == 0 and a < diamond_x < b:
                profile = [
                    (0, 0),
                    (70, 0),
                    (260, HEIGHT),
                    (340, HEIGHT),
                    (530, 0),
                    (length, 0),
                ]
                name = "Diamond viaduct " + label
                bridge = ("Diamond", length / 2)
            if q % 2 == 1:
                name = "Northway " + label + " " + str(i + 1)
                if a < 0 < b:
                    profile = [(0, HEIGHT), (length, HEIGHT)]
                    name = "Clover viaduct " + label
                    bridge = ("Cloverleaf", length / 2)
                elif a == -OUTER_S:
                    profile = [(0, 0), (50, 0), (length - 28, HEIGHT), (length, HEIGHT)]
                elif b == OUTER_S:
                    profile = [(0, HEIGHT), (28, HEIGHT), (length - 50, 0), (length, 0)]
            heading = 0
            origin, xy, parts = 0 if not q % 2 else C, (a, -HALF), [(length, 0)]
            # The northern ends turn into the east side of the circuit.
            if q == 1 and k is None:
                k = 1202
                parts = [
                    (NORTH - BEND - a, 0),
                    arc(BEND + HALF, PI / 2),
                    (TANGENT - TURN - STEM, 0),
                ]
            if q == 3 and j is None:
                j = 1201
                heading = PI / 2
                origin, xy = 0, (-NORTH + HALF, FORK)
                parts = [(TANGENT - FORK, 0), arc(BEND - HALF), (NORTH - BEND + b, 0)]
                si, rin = (
                    36,
                    302,
                )  # The merge from the trumpet opens the leading 36 m of edge marking.
            road(
                base + i,
                name,
                origin,
                q,
                xy,
                heading,
                parts,
                j,
                k,
                n=3,
                speed=90,
                profile=profile,
                bridge=bridge,
                overlap=(si if rin > 0 else 0, so if rout < 0 else 0),
            )


def node(q, slot):
    return 1000 + q * 10 + slot + (2 if q == 0 else 0)


def cloverleaf():
    for q in range(4):
        label = "ENWS"[q]
        # Clockwise 270-degree loops convert a left turn into three right quadrants.
        length = 1.5 * PI * LOOP
        z = HEIGHT if q % 2 else 0.0
        road(
            201 + q,
            "Loop " + label + "–" + "ENWS"[(q + 1) % 4],
            C,
            q,
            (INNER_S, -OUT),
            0,
            [arc(LOOP)] * 3,
            node(q, 2),
            node((q + 1) % 4, 1),
            speed=35,
            profile=[(0, z), (20, z), (length - 20, HEIGHT - z), (length, HEIGHT - z)],
            overlap=(18, 18),
        )
        road(
            211 + q,
            "Outer " + label + "–" + "ENWS"[(q - 1) % 4],
            C,
            q,
            (-OUTER_S, -OUT),
            0,
            [arc(OUTER)],
            node(q, 0),
            node((q - 1) % 4, 3),
            speed=60,
            overlap=(47, 47),
        )


def shift(run, rise):
    """Two tangent arcs, with parallel start and end tangents."""
    radius = (run**2 + rise**2) / (4 * rise)
    angle = 2 * math.atan(rise / run)
    return [arc(radius, angle), arc(radius, -angle)]


def diamond():
    # West side of the circuit and the two diamond ramp terminals.
    for idx, (a, b, j, k) in enumerate(
        [(-490, -122, None, 501), (-58, 58, 501, 502), (122, NORTH - BEND, 502, 1200)]
    ):
        for north in (True, False):
            name = ["Parkway South", "Parkway underpass", "Parkway North"][idx] + (
                " N" if north else " S"
            )
            if idx == 2:
                if north:
                    road(
                        52,
                        name,
                        D,
                        0,
                        (HALF, a),
                        PI / 2,
                        [(b - a, 0), arc(BEND - HALF), (TANGENT + STEM + RING, 0)],
                        j,
                        k,
                        n=3,
                        speed=70,
                    )
                else:
                    road(
                        55,
                        name,
                        0,
                        0,
                        (-TURN - STEM, NORTH + HALF),
                        PI,
                        [
                            (TANGENT - TURN - STEM, 0),
                            arc(BEND + HALF, PI / 2),
                            (b - a, 0),
                        ],
                        1203,
                        j,
                        n=3,
                        speed=70,
                        overlap=(40, 0),
                    )
            elif north:
                road(
                    50 + idx,
                    name,
                    D,
                    0,
                    (HALF, a),
                    PI / 2,
                    [(b - a, 0)],
                    j,
                    k,
                    n=3,
                    speed=60,
                )
            else:
                road(
                    54 - idx,
                    name,
                    D,
                    0,
                    (-HALF, b),
                    -PI / 2,
                    [(b - a, 0)],
                    k,
                    j,
                    n=3,
                    speed=60,
                )
    for q in [0, 2]:
        j = 501 + q // 2
        east = 1000 if q == 0 else 1024
        a, b = 61 + q, 62 + q
        curves = shift(238.0, 90 - OUT)
        label = "ENWS"[q]
        road(
            a,
            "Diamond exit " + label,
            D,
            q,
            (-300, -OUT),
            0,
            list(reversed(curves)) + [(30, 0)],
            east,
            j,
            speed=55,
            overlap=(40, 0),
            stop=True,
        )
        road(
            b,
            "Diamond entry " + label,
            D,
            q,
            (32, -90),
            0,
            [(30, 0)] + curves,
            j,
            east + 1,
            speed=55,
            overlap=(0, 40),
        )
        s, n, outs, outn = (50, 53, 54, 51) if q == 0 else (55, 51, 52, 53)
        terminal = "Diamond " + ("south" if q == 0 else "north")
        # Separate turn paths preserve the cross street's inner and outer lanes.
        for index, (src, dst, start, h, parts) in enumerate(
            [
                ((s, -3), (outn, -3), (OUT, -122), PI / 2, [(64, 0)]),
                ((n, -3), (outs, -3), (-OUT, -58), -PI / 2, [(64, 0)]),
                ((a, -1), (outs, -3), (-32, -90), 0, [arc(32 - OUT), (OUT, 0)]),
                ((a, -1), (outn, -1), (-32, -90), 0, [(HALF, 0), arc(32, PI / 2)]),
                ((s, -3), (b, -1), (OUT, -122), PI / 2, [(OUT, 0), arc(32 - OUT)]),
                ((n, -1), (b, -1), (-HALF, -58), -PI / 2, [arc(32, PI / 2), (HALF, 0)]),
                *[
                    (
                        (src, -m),
                        (dst, -m),
                        (sign * (HALF + (m - 1) * WIDTH), -90 - 32 * sign),
                        sign * PI / 2,
                        [(64, 0)],
                    )
                    for sign, src, dst in [(1, s, outn), (-1, n, outs)]
                    for m in (1, 2)
                ],
            ]
        ):
            i = 71 + q * 3 + index if index < 6 else 101 + q * 2 + index - 6
            road(
                i,
                terminal + " turn " + str(index + 1),
                D,
                q,
                start,
                h,
                parts,
                None,
                None,
                via=(j, src, dst),
                speed=30 if 2 <= index < 6 else 60,
            )
            connection(j, terminal, src[0], i, [(src[1], -1, 0)], False)
        for major in [s, n]:
            element(junctions[j], "priority", high=major, low=a)


def trumpet():
    # Trumpet. Through traffic stays at grade. The loop and the sweeping
    # semi-direct ramp share a raised crossing, then diverge in elevation.
    fork = TURN + STEM
    tip = RING + STEM
    rise = RING + OUT
    apex = TURN + OUT
    for j, src, dst, ramp, shared in [
        (1200, 52, 90, 301, 18),
        (1201, 90, 40, -302, 36),
        (1202, 34, 91, 303, 40),
        (1203, 91, 55, -304, 40),
    ]:
        name = "Trumpet " + ("exit " if ramp > 0 else "merge ") + str(abs(ramp))
        branch(j, name, src, dst, ramp, shared)
    road(
        90,
        "Northern link E",
        0,
        0,
        (tip, NORTH - HALF),
        0,
        [(FORK - tip, 0)],
        1200,
        1201,
        n=3,
        speed=80,
        overlap=(18, 0),
    )
    road(
        91,
        "Northern link W",
        0,
        0,
        (fork, NORTH + HALF),
        PI,
        [(2 * fork, 0)],
        1202,
        1203,
        n=3,
        speed=80,
        overlap=(40, 0),
    )
    road(
        92,
        "Northern spur N",
        0,
        0,
        (STEM, NORTH + apex),
        PI / 2,
        [(195, 0)],
        1204,
        None,
        speed=65,
        overlap=(35, 0),
    )
    road(
        93,
        "Northern spur S",
        0,
        0,
        (-STEM, NORTH + apex + 195),
        -PI / 2,
        [(195, 0)],
        None,
        1205,
        speed=65,
    )
    for ramp in [301, 303]:
        connection(1204, "Trumpet north merge", ramp, 92, [(-1, -1, 35)])
    for ramp in [302, 304]:
        connection(1205, "Trumpet south fork", 93, ramp, [(-1, -1, 35)])
    circle = 1.5 * PI * RING
    road(
        301,
        "Trumpet loop E–N",
        0,
        0,
        (tip, NORTH - OUT),
        0,
        [arc(RING)] * 3 + [(rise + apex, 0)],
        1200,
        1204,
        speed=35,
        bridge=("Trumpet", circle + rise),
        profile=[
            (0, 0),
            (18, 0),
            (circle - 12, HEIGHT),
            (circle + rise + 32, HEIGHT),
            (circle + rise + apex - 35, 0),
            (circle + rise + apex, 0),
        ],
        overlap=(18, 0),
    )
    bend = RING + 2 * STEM
    road(
        302,
        "Trumpet flyover S–E",
        0,
        0,
        (-STEM, NORTH + apex),
        -PI / 2,
        [(apex + rise, 0), arc(bend, PI / 2)] + shift(FORK - tip, bend + RING),
        1205,
        1201,
        speed=45,
        bridge=("Trumpet", apex),
        profile=[
            (0, 0),
            (35, 0),
            (apex - 32, HEIGHT),
            (apex + rise, HEIGHT),
            (apex + rise + 220, 0),
        ],
        overlap=(35, 36),
    )
    road(
        303,
        "Trumpet outer W–N",
        0,
        0,
        (fork, NORTH + OUT),
        PI,
        [arc(TURN)],
        1202,
        1204,
        speed=60,
        overlap=(40, 35),
    )
    road(
        304,
        "Trumpet outer S–W",
        0,
        0,
        (-STEM, NORTH + apex),
        -PI / 2,
        [arc(TURN)],
        1205,
        1203,
        speed=60,
        overlap=(35, 40),
    )


if __name__ == "__main__":
    mainlines()
    cloverleaf()
    diamond()
    trumpet()
    root.extend(junctions.values())
    ET.indent(root)
    path = Path(__file__).resolve().parents[1] / "assets/maps/Interchanges.xodr"
    path.write_text(ET.tostring(root, encoding="unicode") + "\n", encoding="utf-8")
