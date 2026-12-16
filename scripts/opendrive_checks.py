"""Independent checks on OpenDRIVE XML, before Movara normalizes the source."""

import math
import xml.etree.ElementTree as ET
from itertools import pairwise


def sections(road):
    return [
        section
        for layer in road.findall("lanes")
        if layer.get("layer", "permanent") == "permanent"
        for section in layer.findall("laneSection")
    ]


def lanes(section):
    return {int(lane.attrib["id"]): lane for lane in section.findall("*/lane")}


def lane_issues(road):
    for layer in road.findall("lanes"):
        for section in layer.findall("laneSection"):
            for side, sign in (("right", -1), ("left", 1)):
                ids = sorted(
                    int(l.attrib["id"]) * sign for l in section.findall(f"{side}/lane")
                )
                previous = 0
                for value in ids:
                    if value != previous + 1:
                        yield {
                            "code": "lane_order",
                            "road": road.get("id"),
                            "layer": layer.get("layer", "permanent"),
                            "s": float(section.attrib["s"]),
                            "side": side,
                            "expected": (previous + 1) * sign,
                            "actual": value * sign,
                            "action": "Verify missing lanes and rebind affected links before renumbering.",
                        }
                    previous = value
    base = sections(road)
    for first, second in pairwise(base):
        if any(s.get("singleSide") == "true" for s in (first, second)):
            continue
        for source, target, link, back in (
            (first, second, "successor", "predecessor"),
            (second, first, "predecessor", "successor"),
        ):
            targets = lanes(target)
            for lane_id, lane in lanes(source).items():
                for ref in lane.findall(f"link/{link}"):
                    if ref.get("layer", "permanent") != "permanent":
                        continue
                    other = int(ref.attrib["id"])
                    if other not in targets:
                        code = "missing_lane"
                    elif lane_id not in {
                        int(v.attrib["id"])
                        for v in targets[other].findall(f"link/{back}")
                        if v.get("layer", "permanent") == "permanent"
                    }:
                        code = "lane_link_not_reciprocal"
                    else:
                        continue
                    yield {
                        "code": code,
                        "road": road.get("id"),
                        "s": float(second.attrib["s"]),
                        "lane": lane_id,
                        "link": link,
                        "target": other,
                        "action": "Check both sides of the physical seam and update both lane links.",
                    }


def cross_path_issues(junction, path, roads):
    context = {"junction": junction.get("id"), "cross_path": path.get("id")}
    crossing = roads.get(path.get("crossingRoad"))
    if crossing is None:
        yield dict(
            code="missing_road",
            **context,
            road=path.get("crossingRoad"),
            action="Identify the intended crossing road.",
        )
    for end in ("start", "end"):
        road_id = path.get("roadAt" + end.title())
        road = roads.get(road_id)
        if road is None:
            yield dict(
                code="missing_road",
                **context,
                end=end,
                road=road_id,
                action="Rebind the landing to an existing road.",
            )
        for link in path.findall(end + "LaneLink"):
            station = float(link.attrib["s"])
            if road is not None:
                length = float(road.attrib["length"])
                if not 0 <= station <= length:
                    yield dict(
                        code="landing_outside_road",
                        **context,
                        end=end,
                        road=road_id,
                        s=station,
                        length=length,
                        action="Project the crossing endpoint onto the intended walking or biking lane and verify containment.",
                    )
            for owner, field in ((road, "from"), (crossing, "to")):
                if owner is None:
                    continue
                at = (
                    station
                    if field == "from"
                    else (0 if end == "start" else float(owner.attrib["length"]))
                )
                lane_id = int(link.attrib[field])
                candidates = [
                    s
                    for s in sections(owner)
                    if float(s.attrib["s"]) <= at
                    and (
                        s.get("singleSide") != "true"
                        or s.find("left" if lane_id > 0 else "right") is not None
                    )
                ]
                lane = lanes(candidates[-1]).get(lane_id) if candidates else None
                kind = lane.get("type") if lane is not None else None
                if kind not in ("walking", "biking", "sidewalk"):
                    yield dict(
                        code="missing_cross_path_lane"
                        if lane is None
                        else "cross_path_lane_type",
                        **context,
                        end=end,
                        field=field,
                        road=owner.get("id"),
                        s=at,
                        lane=lane_id,
                        lane_type=kind,
                        action="Check the landing geometry and link the walking or biking strip, not its curb or motor lane.",
                    )


def reference_issues(root, roads):
    pools = {
        "road": set(roads),
        "junction": {j.get("id") for j in root.findall("junction")},
        "signal": {
            s.get("id")
            for s in root.findall("road/signals/signal")
            + root.findall("road/signals/signal/staticBoard/sign")
        },
        "object": {o.get("id") for o in root.findall("road/objects/object")},
        "controller": {c.get("id") for c in root.findall("controller")},
    }

    def check(source, kind, target):
        if kind in pools and target not in pools[kind]:
            yield {
                "code": "missing_reference",
                "source": source,
                "kind": kind,
                "target": target,
                "action": "Restore the missing definition or rebind its reference to the intended target.",
            }

    for rid, road in roads.items():
        for link in road.findall("link/*"):
            yield from check(
                f"road {rid} {link.tag}", link.get("elementType"), link.get("elementId")
            )
        for ref in road.findall("objects/objectReference"):
            yield from check(f"road {rid} objectReference", "object", ref.get("id"))
        for ref in road.findall("signals/signalReference"):
            yield from check(f"road {rid} signalReference", "signal", ref.get("id"))
        for signal in (
            road.findall("signals/signal")
            + road.findall("signals/signal/staticBoard/sign")
            + road.findall("signals/signal/staticBoard")
            + road.findall("signals/signal/vmsBoard")
        ):
            source = f"road {rid} {signal.tag} {signal.get('id', '')}".rstrip()
            for ref in signal.findall("positionRoad"):
                yield from check(source, "road", ref.get("roadId"))
            for ref in signal.findall("reference"):
                yield from check(source, ref.get("elementType"), ref.get("elementId"))
            for ref in signal.findall("dependency"):
                yield from check(source, "signal", ref.get("id"))
    for group in root.findall("junctionGroup"):
        for ref in group.findall("junctionReference"):
            yield from check(
                f"junction group {group.get('id')}", "junction", ref.get("junction")
            )
    for c in root.findall("controller"):
        for ref in c.findall("control"):
            yield from check(f"controller {c.get('id')}", "signal", ref.get("signalId"))
    for j in root.findall("junction"):
        source = f"junction {j.get('id')}"
        for ref in j.findall("controller"):
            yield from check(source, "controller", ref.get("id"))
        for connection in j.findall("connection"):
            for attr in ("incomingRoad", "connectingRoad", "linkedRoad"):
                if attr in connection.attrib:
                    yield from check(
                        f"{source} connection {connection.get('id')} {attr}",
                        "road",
                        connection.get(attr),
                    )
        for path in j.findall("crossPath"):
            yield from cross_path_issues(j, path, roads)


def polynomial(records, station):
    """Translate a cubic to the start of a common interval."""
    active = [(at, p) for at, p in records if at <= station]
    if not active:
        return (0.0, 0.0, 0.0, 0.0)
    at, p = active[-1]
    a, b, c, d = (float(p.attrib[key]) for key in "abcd")
    x = station - at
    return a + x * (b + x * (c + x * d)), b + x * (2 * c + 3 * d * x), c + 3 * d * x, d


def extent(section, layer, side):
    profiles = [[(float(p.attrib["s"]), p) for p in layer.findall("laneOffset")]]
    group = sorted(
        section.findall(f"{side}/lane"), key=lambda lane: abs(int(lane.attrib["id"]))
    )
    for lane in group:
        width = lane.findall("width")
        if not width:
            if (
                any(not b.findall("border") or b.findall("width") for b in group)
                or profiles[0]
            ):
                return None
            # The outer border is a signed t-coordinate, regardless of XML order.
            return [
                [
                    (float(section.attrib["s"]) + float(p.attrib["sOffset"]), p)
                    for p in group[-1].findall("border")
                ]
            ]
        profiles.append(
            [
                (float(section.attrib["s"]) + float(p.attrib["sOffset"]), p)
                for p in width
            ]
        )
    return profiles


def edge(profiles, side, at):
    sign = 1 if side == "left" else -1
    offset, *widths = (polynomial(p, at) for p in profiles)
    return [sign * v + sum(w[i] for w in widths) for i, v in enumerate(offset)]


def evaluate(coeffs, x):
    a, b, c, d = coeffs
    return a + x * (b + x * (c + x * d))


def maximum(coeffs, span):
    _, b, c, d = coeffs
    points = [0.0, span]
    if d:
        disc = c * c - 3 * b * d
        if disc >= 0:
            q = -c - math.copysign(math.sqrt(disc), c)
            if q:
                points.extend((q / (3 * d), b / q))
    elif c:
        points.append(-b / (2 * c))
    return max((x for x in points if 0 <= x <= span), key=lambda x: evaluate(coeffs, x))


def spans(layer, length):
    records = layer.findall("laneSection")
    for i, s in enumerate(records):
        start = float(s.attrib["s"])
        end = float(records[i + 1].attrib["s"]) if i + 1 < len(records) else length
        yield (
            s,
            start,
            start + float(s.attrib["length"]) if "length" in s.attrib else end,
        )


def temporary_contacts(road, base, overlay, length):
    """A link to a temporary lane requires an active overlay across that seam."""
    intervals = list(spans(overlay, length))
    for layer in (base, overlay):
        for source, start, end in spans(layer, length):
            for direction, at in (("predecessor", start), ("successor", end)):
                if not 0 < at < length:
                    continue  # A road endpoint can refer to another road.
                ids = {
                    n
                    for candidate, lo, hi in intervals
                    if (lo < at <= hi if direction == "predecessor" else lo <= at < hi)
                    for n in lanes(candidate)
                }
                missing = [
                    (n, int(ref.attrib["id"]))
                    for n, lane in lanes(source).items()
                    for ref in lane.findall(f"link/{direction}[@layer='temporary']")
                    if int(ref.attrib["id"]) not in ids
                ]
                if missing:
                    yield {
                        "code": "missing_temporary_contacts",
                        "road": road.get("id"),
                        "layer": layer.get("layer", "permanent"),
                        "s": at,
                        "link": direction,
                        "missing_pairs": missing,
                        "action": "Verify the layer and lane IDs across the seam. Outside a work zone, reference the permanent strip.",
                    }


def work_zone_issues(road):
    overlay = road.find("lanes[@layer='temporary']")
    if overlay is None:
        return
    base = next(
        (
            l
            for l in road.findall("lanes")
            if l.get("layer", "permanent") == "permanent"
        ),
        None,
    )
    if base is None:
        raise ValueError("Missing permanent lane layer")
    length = float(road.attrib["length"])
    yield from temporary_contacts(road, base, overlay, length)
    for temporary, begin, end in spans(overlay, length):
        for permanent, start, stop in spans(base, length):
            lo, hi = max(start, begin), min(stop, end)
            if lo >= hi:
                continue
            for side in ("left", "right"):
                if temporary.find(side) is None:
                    continue
                a = extent(permanent, base, side)
                b = extent(temporary, overlay, side)
                if a is None or b is None:
                    yield {
                        "code": "unresolved_width",
                        "road": road.get("id"),
                        "side": side,
                        "start": lo,
                        "end": hi,
                        "action": "Provide a width profile to verify the temporary footprint.",
                    }
                    continue
                knots = {lo, hi} | {
                    at for profile in a + b for at, _ in profile if lo < at < hi
                }
                for left, right in pairwise(sorted(knots)):
                    p, t = edge(a, side, left), edge(b, side, left)
                    diff = [v - u for u, v in zip(p, t, strict=True)]
                    x = maximum(diff, right - left)
                    excess = evaluate(diff, x)
                    if excess > 1.001e-6:
                        yield {
                            "code": "temporary_lane_overflow",
                            "road": road.get("id"),
                            "side": side,
                            "start": left,
                            "end": right,
                            "s": left + x,
                            "permanent_extent": evaluate(p, x),
                            "temporary_extent": evaluate(t, x),
                            "excess": excess,
                            "action": "Check the lane offsets and width profiles on both layers, including the transitions.",
                        }


def semantic_issues(path):
    """Report multiple source inconsistencies separately from XSD and compile results."""
    try:
        root = ET.parse(path).getroot()
        roads = {r.attrib["id"]: r for r in root.findall("road")}
        yield from reference_issues(root, roads)
        for road in roads.values():
            yield from lane_issues(road)
            yield from work_zone_issues(road)
    except (ET.ParseError, KeyError, ValueError) as exc:
        yield {
            "code": "invalid_input",
            "detail": str(exc),
            "action": "Resolve malformed or missing XML fields before completing the semantic checks.",
        }


def missing_records(before, after):
    """Track occurrence counts even when another instance keeps a path alive."""
    paths = (
        "road/objects/bridge",
        "road/objects/tunnel",
        "road/objects/objectReference",
        "road/objects/object/repeat",
        "road/objects/object/surface/CRG",
        "road/surface/CRG",
        "junction/surface/CRG",
        "road/signals/signal/positionRoad",
        "road/signals/signal/positionInertial",
        "road/signals/signal/semantics",
        "road/signals/signal/staticBoard",
        "road/signals/signal/vmsBoard",
        "road/signals/signal/vmsBoard/displayArea",
        "road/signals/signal/staticBoard/sign",
        "junctionGroup/junctionReference",
        "road/railroad/switch",
        "station/platform/segment",
    )
    for path in paths:
        key = f"OpenDRIVE/{path}"
        if before[key] > after[key]:
            yield {
                "code": "lost_records",
                "path": path,
                "input": before[key],
                "output": after[key],
                "action": "Review source-only records and verify that each instance survived export.",
            }
