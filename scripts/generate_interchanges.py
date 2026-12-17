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


def chevrons(objects, road_id, length, curvature, exit_side, shared):
    """Project paint into the gap between the straight edge and a tangent circular ramp."""
    assert curvature < 0
    radius = -1 / curvature

    def station(d):
        return d if exit_side else length - d

    # At ramp station d, the straight edge lies at transverse offset
    # (R - lane width) / cos(d/R) - R in the ramp's Frenet frame.
    def gap(d):
        return (radius - WIDTH) / math.cos(d / radius) - radius

    start = max(shared, radius * math.acos((radius - WIDTH) / (radius + 0.65)))
    end = radius * math.acos((radius - WIDTH) / (radius + 3.1))
    count = max(3, round((end - start) / 2.15))
    mid = (start + end) / 2
    obj = element(
        objects,
        "object",
        id=2000 + road_id * 2 + int(exit_side),
        type="roadMark",
        name="Gore",
        s=station(mid),
        t=gap(mid) / 2,
        zOffset=0,
        hdg=0,
        length=end - start,
        width=gap(end),
    )
    # OpenDRIVE orders pavement objects before the bridge record.
    objects.remove(obj)
    objects.insert(0, obj)
    outlines = element(obj, "outlines")
    for i in range(count):
        d = start + (end - start) * (i + 0.5) / count
        depth = min(0.95, gap(d) * 0.38)
        points = [
            (d, 0.08),
            (d - depth, gap(d - depth) / 2),
            (d, gap(d) - 0.08),
            (d + 0.36, gap(d + 0.36) - 0.08),
            (d - depth + 0.36, gap(d - depth + 0.36) / 2),
            (d + 0.36, 0.08),
        ]
        outline = element(outlines, "outline", id=i, closed="true", outer="true")
        for j, (u, v) in enumerate(points):
            element(
                outline, "cornerRoad", id=i * 6 + j, s=station(u), t=v, dz=0, height=0
            )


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

    def lane(side, lid):
        strip = element(side, "lane", id=lid, type="driving")
        if via:
            links = element(strip, "link")
            element(links, "predecessor", id=via[1][1])
            element(links, "successor", id=via[2][1])
        element(strip, "width", sOffset=0, a=WIDTH, b=0, c=0, d=0)
        return strip

    def shoulder(side, lid, width, end=None, start_s=0, finish=None):
        strip = element(side, "lane", id=lid, type="shoulder")
        if start_s:
            element(strip, "width", sOffset=0, a=width, b=0, c=0, d=0)
        span = (finish or length) - start_s
        delta = 0 if end is None else end - width
        element(
            strip,
            "width",
            sOffset=start_s,
            a=width,
            b=0,
            c=3 * delta / span**2,
            d=-2 * delta / span**3,
        )
        if finish:
            element(strip, "width", sOffset=finish, a=end, b=0, c=0, d=0)

    if not via:
        shoulder(element(ls, "left"), 1, 0.75 if n == 3 else 1.0)
    elif any(k > 0 for _, k in parts):
        # Carry the back edge of the one-way ramp up to the cross street.
        if parts[0][1] == 0:
            shoulder(element(ls, "left"), 1, 1.0, 0, start_s=4, finish=7)
        else:
            shoulder(
                element(ls, "left"), 1, 0, 1.0, start_s=length - 7, finish=length - 4
            )
    element(element(ls, "center"), "lane", id=0, type="none")
    right = element(ls, "right")
    for j in range(1, n + 1):
        lane(right, -j)
    if not via:
        shoulder(right, -n - 1, 2.5 if n == 3 else 1.75)
    elif any(k < 0 for _, k in parts):
        mark(right[0], 0, "solid")
        # The outside of each right turn carries the shoulder around the corner.
        shoulder(
            right,
            -2,
            1.75 if via[1][1] == -1 else 2.5,
            1.75 if via[2][1] == -1 else 2.5,
        )
    elif via[1][1] == via[2][1] == -3:
        # The opposite corner borders the back of a one-way ramp.
        if heading > 0:
            shoulder(right, -2, 0, 2.5, start_s=length / 2, finish=length / 2 + 1)
        else:
            shoulder(right, -2, 2.5, 0, start_s=length / 2 - 1, finish=length / 2)
    if bridge or (not via and jout in (501, 502)):
        objects = element(r, "objects")
    if bridge is not None:
        site, station = bridge
        element(
            objects,
            "bridge",
            id=700 + i,
            name=site + " interchange",
            s=station - 24,
            length=48,
            type="concrete",
        )
    if not via and jout in (501, 502):
        element(
            objects,
            "object",
            id=600 + i,
            type="roadMark",
            name="StopLine",
            s=length - 1,
            t=-n * WIDTH / 2,
            zOffset=0,
            hdg=PI / 2,
            length=n * WIDTH,
            width=0.35,
        )
        sig = element(
            element(r, "signals"),
            "signal",
            s=length - 1,
            t=-n * WIDTH - (2.5 if n == 3 else 1.75) - 0.6,
            id=500 + i,
            name="Terminal signal",
            type="1000001",
            subtype="-1",
            country="CN",
            orientation="+",
            zOffset=2,
            dynamic="yes",
        )
        element(sig, "validity", fromLane=-n, toLane=-1)
        element(
            sig, "reference", elementType="object", elementId=600 + i, type="stopLine"
        )


def mark(strip, s, kind, color="white"):
    element(
        strip,
        "roadMark",
        sOffset=s,
        type=kind,
        weight="standard",
        color=color,
        laneChange="none" if kind == "solid" else "both",
        width=0.15,
    )


def mark_branches():
    """Derive every opening from the actual fork/merge. All carriageways run in increasing s."""
    openings = {}
    for junction in junctions.values():
        if junction.get("type") != "direct":
            continue
        links = junction.findall("connection")
        split = links[0].get("incomingRoad") == links[1].get("incomingRoad")
        flank = "linkedRoad" if split else "incomingRoad"
        arms = [roads[int(link.attrib[flank])] for link in links]

        def curvature(r, split=split):
            part = r.findall("planView/geometry")[0 if split else -1]
            arc = part.find("arc")
            return float(arc.attrib["curvature"]) if arc is not None else 0.0

        # The outside arm curves clockwise away from its straight neighbour.
        ramp, through = sorted(arms, key=curvature)
        assert curvature(ramp) < 0 and curvature(through) == 0
        radius = -1 / curvature(ramp)
        d = math.sqrt(WIDTH * (2 * radius - WIDTH))
        turn = radius * math.acos(1 - WIDTH / radius)
        openings[through, split, "right"] = d
        openings[ramp, split, "left"] = turn
        objects = ramp.find("objects")
        if objects is None:
            objects = element(ramp, "objects")
        chevrons(
            objects,
            int(ramp.attrib["id"]),
            float(ramp.attrib["length"]),
            curvature(ramp),
            split,
            turn,
        )

    for r in roads.values():
        if r.get("junction") != "-1":
            continue
        mark_carriageway(r, openings)


def mark_carriageway(r, openings):
    length = float(r.attrib["length"])

    def edge(strip, side, color="white"):
        a, b = (openings.get((r, begin, side), 0.0) for begin in (True, False))
        assert a + b < length
        if a:
            mark(strip, 0, "none")
        mark(strip, a, "solid", color)
        if b:
            mark(strip, length - b, "none")

    lanes = r.findall("lanes/laneSection/right/lane[@type='driving']")
    edge(
        r.find("lanes/laneSection/center/lane"),
        "left",
        "yellow" if len(lanes) > 1 else "white",
    )
    edge(lanes[-1], "right")
    if len(lanes) == 1:
        return

    # Protect the divider inside the outer through lane. Do not close
    # the entry itself or block the entire weaving section.
    def protection(begin, outer):
        link = r.find("link/" + ("predecessor" if begin else "successor"))
        if link is None:
            return 0
        if junctions[int(link.attrib["elementId"])].get("type") == "default":
            return 0 if begin else 26
        if not outer:
            return 0
        gap = openings.get((r, begin, "right"), 0)
        # Reserve an approach before the merge opening, even on short links.
        lead = 18 if begin else 50
        return max(gap, min(length * 0.4, max(32, gap + lead)))

    for strip in lanes[:-1]:
        a, b = (
            protection(True, strip == lanes[-2]),
            protection(False, strip == lanes[-2]),
        )
        if a:
            mark(strip, 0, "solid")
        mark(strip, a, "broken")
        if b:
            mark(strip, length - b, "solid")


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
        cuts = [(-limit, None)]
        for index, (x, ramp, shared) in enumerate(events):
            j = 1000 + q * 10 + index
            title = (
                ("Diamond" if abs(ramp) < 100 else "Clover")
                + " "
                + label
                + (" exit " if ramp > 0 else " merge ")
                + str(abs(ramp))
            )
            cuts.append((x, j))
            branch(j, title, base + index, base + index + 1, ramp, shared)
        for i, ((a, j), (b, k)) in enumerate(pairwise(cuts + [(limit, None)])):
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
        )


def shift(run, rise):
    """Two tangent arcs, with parallel start and end tangents."""
    radius = (run**2 + rise**2) / (4 * rise)
    angle = 2 * math.atan(rise / run)
    return [arc(radius, angle), arc(radius, -angle)]


def diamond():
    # West side of the circuit and the two diamond ramp terminals.
    # A minor arm crosses only the carriageway and a small curb return.
    # The cross street crosses a single lane, not another six-lane road.
    reach = WIDTH + 7.4
    across = OUT + reach
    low, high = -90 - reach, -90 + reach
    for idx, (a, b, j, k) in enumerate(
        [
            (-490, low, None, 501),
            (high, -high, 501, 502),
            (-low, NORTH - BEND, 502, 1200),
        ]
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
            list(reversed(curves)) + [(62 - across, 0)],
            east,
            j,
            speed=55,
        )
        road(
            b,
            "Diamond entry " + label,
            D,
            q,
            (across, -90),
            0,
            [(62 - across, 0)] + curves,
            j,
            east + 1,
            speed=55,
        )
        s, n, outs, outn = (50, 53, 54, 51) if q == 0 else (55, 51, 52, 53)
        terminal = "Diamond " + ("south" if q == 0 else "north")
        # Separate turn paths preserve the cross street's inner and outer lanes.
        for index, (src, dst, start, h, parts) in enumerate(
            [
                ((s, -3), (outn, -3), (OUT, low), PI / 2, [(2 * reach, 0)]),
                ((n, -3), (outs, -3), (-OUT, high), -PI / 2, [(2 * reach, 0)]),
                ((a, -1), (outs, -3), (-across, -90), 0, [arc(reach)]),
                (
                    (a, -1),
                    (outn, -1),
                    (-across, -90),
                    0,
                    [(OUT + HALF, 0), arc(reach, PI / 2)],
                ),
                ((s, -3), (b, -1), (OUT, low), PI / 2, [arc(reach)]),
                (
                    (n, -1),
                    (b, -1),
                    (-HALF, high),
                    -PI / 2,
                    [arc(reach, PI / 2), (OUT + HALF, 0)],
                ),
                *[
                    (
                        (src, -m),
                        (dst, -m),
                        (sign * (HALF + (m - 1) * WIDTH), -90 - reach * sign),
                        sign * PI / 2,
                        [(2 * reach, 0)],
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
    )


if __name__ == "__main__":
    mainlines()
    cloverleaf()
    diamond()
    trumpet()
    mark_branches()
    for jid, junction in junctions.items():
        if junction.get("type") != "default":
            continue
        control = element(root, "controller", id=jid, name=junction.attrib["name"])
        incoming = {
            int(c.attrib["incomingRoad"]) for c in junction.findall("connection")
        }
        for rid in sorted(incoming):
            for signal in roads[rid].findall("signals/signal"):
                element(
                    control, "control", signalId=signal.attrib["id"], type="vehicle"
                )
        element(junction, "controller", id=jid, type="vehicle")
    root.extend(junctions.values())
    ET.indent(root)
    path = Path(__file__).resolve().parents[1] / "assets/maps/Interchanges.xodr"
    path.write_text(ET.tostring(root, encoding="unicode") + "\n", encoding="utf-8")
