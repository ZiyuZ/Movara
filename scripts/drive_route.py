"""Exercise the actual lockstep controller, without setting vehicle poses.

Each trip uses an isolated lockstep session. A local file is loaded into a
temporary project. Existing projects remain open. Uses compiled lane boundaries, live signal phases and nearby actors.
"""

from __future__ import annotations

import argparse
import json
import urllib.request as http
from contextlib import contextmanager
from dataclasses import dataclass
from math import atan, atan2, cos, dist, isfinite, sin, sqrt
from pathlib import Path as FilePath
from urllib.error import HTTPError
from uuid import uuid4

import numpy as np
import shapely as sh
from websockets.sync.client import connect

try:
    from orjson import loads
except ImportError:
    from json import loads

from vehicles.dimensions import MODELS


def request(url, data=None, method=None):
    body = json.dumps(data).encode() if data else None
    try:
        with http.urlopen(
            http.Request(url, body, {'Content-Type': 'application/json'}, method=method)
        ) as r:
            return r.read()
    except HTTPError as err:
        raise SystemExit(err.read().decode()[:1500]) from err


def xy(p):
    return p['x'], p['y']


def lane_name(key):
    section = key.get('section_index', 0)
    mid = f':{section}' if section else ''
    return f'{key["road_id"]}{mid}:{key["lane_id"]}'


def travel_line(surface):
    """Follow Movara's directed path across a taper, including its shared tip."""
    if path := surface.get('travel_path'):
        return sh.LineString([xy(p) for p in path])
    points = [
        ((a['x'] + b['x']) * 0.5, (a['y'] + b['y']) * 0.5)
        for a, b in zip(surface['inner_boundary'], surface['outer_boundary'], strict=True)
    ]
    return sh.LineString(points if surface['key']['lane_id'] < 0 else points[::-1])


class RouteRules:
    """Customise lane changes and speeds without modifying the driver."""

    def __init__(self, speed=8.3, margin=3.4):
        self.speed = speed
        self.margin = margin

    def connector(self, axis, turn):
        return min(self.speed, 4.05 if turn else 11.0)

    def change(self, axis, line, signal):
        end = line.length - (55 if signal and line.length > 100 else 2)
        return min(24.0, end * 0.14), end

    def section(self, axis, lane, line, length, zones, final):
        return line, self.speed


@dataclass(frozen=True)
class SignalGate:
    """Match the controller to the individual approach head shown in the viewport."""

    junction: int
    group: str
    approach: str | None
    left_only: bool
    lane: dict

    @classmethod
    def from_head(cls, signal, leg):
        axis = 'east_west' if signal['signal_group'] == 'EastWest' else 'north_south'
        return cls(
            signal['junction_id'], axis, signal.get('approach'), leg['left_turn_only'], leg['key']
        )

    def color(self, signal):
        scheme = signal['phasing_scheme']
        stage = signal.get('stage_index')
        if stage is not None:
            held = signal['timing']['stages'][stage].get('held_lanes', [])
            if any(
                lane_name(k) == lane_name(self.lane)
                and bool(k.get('opposite')) == bool(self.lane.get('opposite'))
                for k in held
            ):
                return 'Red'
        if self.approach and scheme in ('Custom', 'SplitApproach'):
            if self.left_only:
                index = ('North', 'South', 'East', 'West').index(self.approach)
                return signal['approach_left'][index]
            return signal[self.approach.lower() + '_approach']
        # A dedicated turn lane can have a permissive green in a two-phase program.
        return signal[self.group + ('_left' if self.left_only and scheme == 'ProtectedLeft' else '')]


@dataclass(frozen=True)
class ClearingMovement:
    """A previous green can leave a queue on a crossing or merging connector."""

    signal: SignalGate
    line: sh.LineString
    end: float

    @classmethod
    def along(cls, route, line, signal):
        # Use the receiving edge of the common pavement. Ignore movements
        # which never enter our lane even when their green ends at the same time.
        overlap = line.intersection(route.buffer(2.6, cap_style='flat'))
        if overlap.is_empty:
            return None
        at = sh.line_locate_point(line, sh.points(sh.get_coordinates(overlap)))
        return cls(signal, line, float(np.max(at)))

    def occupied(self, actor):
        box = actor['footprint'].get('Rectangle')
        if not box:
            return False
        p = sh.Point(xy(actor['pose']['position']))
        if self.line.distance(p) > 1.38:
            return False
        at = self.line.project(p)
        # Neither a stopped vehicle behind the entry line nor one which
        # has already cleared the connector still owns the crossing.
        if at < 0.05 or at >= self.line.length - 0.01 or at - box['length'] / 2 > self.end:
            return False
        a = self.line.interpolate(max(0, at - 1))
        b = self.line.interpolate(at + 1)
        return cos(actor['pose']['yaw'] - atan2(b.y - a.y, b.x - a.x)) > 0.87


class LaneRoute:
    """Assemble approach, turning and receiving lanes in travel order."""

    def __init__(self, view, route, stops, rules):
        lanes = {}
        lights = {}
        junctions = {}
        self.crossing_movements = {}
        for signal in view['signals']:
            if signal['dynamic']:
                for leg in signal['approach_lanes']:
                    lights[lane_name(leg['key'])] = signal, leg
        for seg in view['road_surfaces']:
            if seg['kind'] != 'driving':
                continue
            k = seg['key']
            name = k['road_id'] if seg['is_junction_lane'] else lane_name(k)
            lanes[name] = travel_line(seg)
            if seg['is_junction_lane']:
                incoming = name.partition('>')[0]
                if incoming in lights:
                    head = SignalGate.from_head(*lights[incoming])
                    junctions.setdefault(head.junction, []).append((head, lanes[name]))
        self.gates = []
        self.indicators = []
        self.merges = []
        points = []
        self.zones = []
        length = 0.0

        def append(line, limit):
            nonlocal length
            if points:
                gap = dist(points[-1], line.coords[0])
                if gap > 0.26:
                    raise ValueError(f'{previous} to {token} breaks continuity by {gap:.2f} m')
                length += gap
            self.zones.append((length, length + line.length, limit))
            points.extend(line.coords)
            length += line.length

        previous = None
        turns = route.split()
        if not turns:
            raise ValueError('A driving route needs at least one lane')
        for index, token in enumerate(turns):
            entry, *change = token.split('/')
            axis, lane = entry.rsplit(':', 1)
            if entry not in lanes:
                raise ValueError(f'Unknown driving lane {entry}')
            if change and (
                len(change) != 1
                or int(lane) * int(change[0]) <= 0
                or axis + ':' + change[0] not in lanes
            ):
                raise ValueError(f'Invalid lane change {token}')
            if previous:
                connection = previous + '>' + entry
                if connection in lanes:
                    line = lanes[connection]
                    a, b = line.coords[0], line.coords[1]
                    c, d = line.coords[-2], line.coords[-1]
                    theta = sin(atan2(d[1] - c[1], d[0] - c[0]) - atan2(b[1] - a[1], b[0] - a[0]))
                    if abs(theta) > 0.5:
                        self.indicators.append(
                            (length - 32, length + line.length, 'Left' if theta > 0 else 'Right')
                        )
                    append(line, rules.connector(axis, abs(theta) > 0.5))
            line = lanes[entry]
            previous = entry if not change else axis + ':' + change[0]
            if change:
                other = lanes[previous]
                begin, end = rules.change(axis, line, previous in lights)
                if not 0 <= begin < end <= line.length:
                    raise ValueError(f'No room to change lane on {token} ({line.length:.2f} m)')
                samples = np.linspace(0, line.length, int(line.length) + 2)
                t = np.clip((samples - begin) / (end - begin), 0, 1)
                t = t * t * (3 - 2 * t)
                u = sh.get_coordinates(sh.line_interpolate_point(line, samples))
                # Project the other lane at the same longitudinal position on curves.
                j = sh.line_locate_point(other, sh.points(u))
                j[-1] = other.length
                v = sh.get_coordinates(sh.line_interpolate_point(other, j))
                line = sh.LineString(u + (v - u) * t[:, None])
                self.merges.append((length + begin, length + end))
                self.indicators.append(
                    (
                        length + begin - 10,
                        length + end,
                        'Left' if abs(int(lane)) > abs(int(change[0])) else 'Right',
                    )
                )
            line, speed = rules.section(axis, lane, line, length, self.zones, index == len(turns) - 1)
            if index < len(turns) - 1 and previous in lights:
                s, leg = lights[previous]
                light = SignalGate.from_head(s, leg)
                gate = length + line.project(sh.Point(xy(leg['position']))) - rules.margin
                self.gates.append((gate, light))
                connector = lanes.get(previous + '>' + turns[index + 1].split('/')[0])
                if connector is not None:
                    self.crossing_movements[gate] = [
                        conflict
                        for head, other in junctions.get(light.junction, [])
                        if head != light and (conflict := ClearingMovement.along(connector, other, head))
                    ]
            append(line, speed)
            if index == 0:
                self.entry = line
        self.line = sh.LineString(points)
        for x, y, t in stops:
            p = sh.Point(x, y)
            if p.distance(self.line) >= 0.8:
                raise ValueError(f'Stop {x},{y} is {p.distance(self.line):.2f} m from route')
            self.gates.append((self.line.project(p), t))
        self.gates.sort(key=lambda item: item[0])
        # Restrict nearest-point projection to a moving window so a second
        # visit to the start street cannot accidentally skip the circuit.
        self.samples = np.linspace(0, self.line.length, int(self.line.length * 1.4) + 2)
        self.coords = sh.get_coordinates(sh.line_interpolate_point(self.line, self.samples))

    def match(self, x, y, distance):
        start = max(0, np.searchsorted(self.samples, distance - 10) - 1)
        end = np.searchsorted(self.samples, distance + 55) + 2
        window = sh.LineString(self.coords[start:end])
        p = sh.Point(x, y)
        return self.samples[start] + window.project(p), window.distance(p), window

    def initial_distance(self, x, y):
        # Never jump to the final leg when a circuit ends near its start.
        return self.entry.project(sh.Point(x, y))


class ControlledPath(LaneRoute):
    def __init__(self, view, route, stops, rules):
        super().__init__(view, route, stops, rules)
        tangents = np.gradient(self.coords, axis=0)
        self.unit = tangents / np.linalg.norm(tangents, axis=1)[:, None]
        self.left_turns = {}
        for gate, event in self.gates:
            if isinstance(event, int):
                continue
            for start, end, indicator in self.indicators:
                if indicator == 'Left' and start + 20 < gate < start + 33:
                    a, b = np.searchsorted(self.samples, [gate, end])
                    self.left_turns[gate] = a, b
                    break

    def clearing(self, gate, signal, z, actors):
        """Wait for vehicles already inside when conflicting greens end.

        Crawling vehicles may come to a complete stop behind another turn
        and then restart. A constant velocity projection misses that case.
        """
        for movement in self.crossing_movements.get(gate, ()):
            if movement.signal.color(signal) == 'Green':
                continue
            for e in actors:
                if (
                    e['id'] != self.entity and e['kind'].endswith('Vehicle')
                    and abs(e['pose']['position']['z'] - z) <= 3
                    and movement.occupied(e)
                ):
                    return True
        return False

    def oncoming(self, gate, z, actors):
        """Wait for a gap before committing to a permissive left turn."""
        if gate not in self.left_turns:
            return False
        a, b = self.left_turns[gate]
        x, y = self.coords[a]
        u, v = self.unit[a]
        for other in actors:
            if other['id'] == self.entity or not other['kind'].endswith('Vehicle'):
                continue
            p = other['pose']['position']
            if abs(p['z'] - z) > 3:
                continue
            dx, dy = p['x'] - x, p['y'] - y
            gap = dx * u + dy * v
            if gap < 0 or gap > 165 or abs(dx * v - dy * u) > 18:
                continue
            h = other['pose']['yaw']
            px, py = cos(h), sin(h)
            if u * px + v * py > -0.85:
                continue
            # Project the opposing stream through the junction, including
            # cars just starting at the green. Clear its far side first.
            tx, ty = (self.coords[a:b] - xy(p)).T
            crossing = np.flatnonzero(np.abs(tx * py - ty * px) < 1.45 + self.width / 2)
            if not len(crossing):
                continue
            run = (tx * px + ty * py)[crossing]
            if run.max() < -3:
                continue
            clear = 1.6 + (self.samples[a + crossing[-1]] - gate + self.length / 2) / 4.0
            if run.min() < max(other['speed'] * clear, min(44, clear**2)):
                return True
        return False

    def occupied(self, other, s, at, box):
        # A van waiting across a corner can cover part of a turn even
        # when its centre is well outside our route. Use all four separating
        # axes of the two footprints at successive positions on that turn.
        start = max(s, at - self.length - box['length'])
        i, j = np.searchsorted(self.samples, [start, at + self.length + box['length']])
        if i >= j:
            return float('inf')
        dx, dy = (self.coords[i:j] - xy(other['pose']['position'])).T
        u, v = self.unit[i:j].T
        h = other['pose']['yaw']
        a, b = cos(h), sin(h)
        hit = self.footprints_overlap(dx, dy, u, v, a, b, box)
        found = np.flatnonzero(hit)
        if not len(found):
            return float('inf')
        return self.samples[i + found[0]] - s

    def footprints_overlap(self, dx, dy, u, v, a, b, box):
        dot, cross = np.abs(a * u + b * v), np.abs(a * v - b * u)
        front, side = self.length * 0.5 + 0.32, self.width * 0.5 + 0.19
        x, y = box['length'] * 0.5, box['width'] * 0.5
        return (
            (np.abs(dx * u + dy * v) <= front + x * dot + y * cross)
            & (np.abs(dx * v - dy * u) <= side + y * dot + x * cross)
            & (np.abs(dx * a + dy * b) <= x + front * dot + side * cross)
            & (np.abs(dx * b - dy * a) <= y + side * dot + front * cross)
        )

    def turning_gap(self, other, x, y, yaw, box):
        """Clearance to an oncoming driver already starting a left turn.

        A straight velocity extrapolation misses the first part of the arc.
        Project the measured yaw rate until the car crosses our lane or
        straightens at a right angle. A blinker alone cannot establish motion.
        """
        rate = other.get('angular_velocity', {}).get('z', 0.0)
        if rate < 0.10 or not other.get('left_blinker'):
            return float('inf')
        u, v = cos(yaw), sin(yaw)
        ox, oy = xy(other['pose']['position'])
        lateral = (oy - y) * u - (ox - x) * v
        if lateral <= 0:
            return float('inf')
        along = (ox - x) * u + (oy - y) * v
        h = other['pose']['yaw'] - yaw
        speed = other['speed']
        a, b = cos(h), sin(h)
        if b > 0.03:
            return float('inf')
        radius = speed / rate
        remaining = atan2(-a, -b)
        for _ in range(36):
            step = min(rate * 0.1, remaining)
            remaining -= step
            h += step
            c, d = cos(h), sin(h)
            along += radius * (d - b)
            lateral += radius * (a - c) - speed * (0.1 - step / rate)
            a, b = c, d
            reach = (abs(b) * box['length'] + abs(a) * box['width']) * 0.5
            if lateral <= self.width * 0.5 + 0.19 + reach:
                front = (abs(a) * box['length'] + abs(b) * box['width']) * 0.5
                return along - front - self.length * 0.5
        return float('inf')

    def crossing_speed(self, other, x, y, speed, yaw, s, box):
        """Yield before the nose sweeps through an occupied crossing.

        Crossing traffic may not be in the forward lane yet. Compare both
        vehicles at the same future instants. A bus body turns later than
        its path tangent because the rear axle follows the curve.
        """
        if other['speed'] < 0.55:
            return float('inf')
        h = other['pose']['yaw']
        opposing = cos(h - yaw) < -0.3
        a, b = cos(h), sin(h)
        turning = float('inf')
        if opposing:
            room = self.turning_gap(other, x, y, yaw, box)
            turning = max(0.0, 0.75 * (room - 1.5))
        if abs(sin(h - yaw)) < 0.32:
            # A left turn starts almost parallel to the oncoming stream.
            # Look through the bend before deciding that the paths are parallel.
            if not opposing:
                return float('inf')
            j = min(len(self.unit) - 1, np.searchsorted(self.samples, s + max(5.0, 3.5 * speed)))
            if abs(a * self.unit[j, 1] - b * self.unit[j, 0]) < 0.32:
                return turning
        ox, oy = xy(other['pose']['position'])
        vx, vy = xy(other['linear_velocity'])
        if (ox - x) * vx + (oy - y) * vy > 0.0:
            return float('inf')
        horizon = 3.6 if opposing else min(3.3, 1.5 + speed / 3.5)
        times = np.arange(0.1, horizon, 0.1)
        # A stopped driver should still check the first few metres of
        # a restart. Do not assume a crawling vehicle is already at speed.
        d = times * speed + np.minimum(0.85 * times**2, max(0.0, 3.0 - speed) * times)
        at = s + d
        tail = at - 0.5 * self.wheelbase
        # Restrict interpolation to the swept section, even on very long routes.
        lo, hi = np.searchsorted(self.samples, [min(s, tail[0]), at[-1]])
        window = slice(max(0, lo - 1), hi + 1)
        samples = self.samples[window]
        road_x, road_y = self.coords[window].T
        residual = np.maximum(0.0, 1.0 - d / max(1.0, self.wheelbase))
        px = np.interp(at, samples, road_x) + residual * (x - np.interp(s, samples, road_x))
        py = np.interp(at, samples, road_y) + residual * (y - np.interp(s, samples, road_y))
        u = np.interp(tail, samples, self.unit[window, 0])
        v = np.interp(tail, samples, self.unit[window, 1])
        u = u + residual * (cos(yaw) - u)
        v = v + residual * (sin(yaw) - v)
        norm = np.maximum(np.hypot(u, v), 1e-6)
        u, v = u / norm, v / norm
        dx, dy = px - ox - vx * times, py - oy - vy * times
        if opposing:
            # Traffic emerging from a bend may accelerate again. Sweep from
            # constant speed to +2 m/s² for 1.5 s, then hold the gained speed.
            # Lengthen the envelope forward only. The rear stays at its
            # constant-speed position and adjacent lanes stay clear.
            extra = times**2 - np.maximum(0.0, times - 1.5) ** 2
            dx -= 0.5 * extra * a
            dy -= 0.5 * extra * b
            box = {**box, 'length': box['length'] + extra}
        hit = self.footprints_overlap(dx, dy, u, v, a, b, box)
        if not hit.any():
            return turning
        i = int(np.argmax(hit))
        limit = (d[i] - 1.25) / (times[i] + 0.75)
        if opposing:
            # Stop short of the near edge of the opposing lane. Braking
            # towards a future point of impact can leave the front corner
            # inside that lane even when the centre has stopped short.
            reach = (self.length / 2 + 0.32) * np.abs(u * b - v * a)
            reach += (self.width / 2 + 0.19) * np.abs(u * a + v * b)
            overlap = np.abs(dx * b - dy * a) <= reach + box['width'] / 2
            edge = np.argmax(overlap)
            limit = min(limit, 0.82 * (d[edge] - 1.25))
        return min(turning, max(0.0, limit))

    def rear_merge_speed(self, other, s, v, lateral, box):
        """Make room for an overtaking vehicle before leaving our lane.

        On a long bus the outside front corner reaches the next lane well
        before the centre. In particular a second car may be catching us
        while we slow to let the first one pass.
        """
        closing = other['speed'] - v
        h = other['pose']['yaw']
        a, b = cos(h), sin(h)
        horizon = max(8.0, 4.0 * v, v * v / 6.0 + 3.0)
        i, j = np.searchsorted(self.samples, [s, s + horizon])
        if i >= j:
            return float('inf')
        tx, ty = (self.coords[i:j] - xy(other['pose']['position'])).T
        u, w = self.unit[i:j].T
        run = tx * a + ty * b
        side = tx * b - ty * a
        corner = self.length * abs(u * b - w * a) + self.width * abs(u * a + w * b)
        # Reject straight, parallel travel even on narrow streets.
        crossing = np.flatnonzero(
            (abs(side) < (corner + box['width']) * 0.5 + 0.15) & (abs(side) < abs(lateral) - 0.015)
        )
        if not crossing.size:
            return float('inf')
        k = crossing[0]
        front = (self.length + box['length']) * 0.5
        advance = self.samples[i + k] - s
        # A gap is usable only if the following driver can match our
        # speed after reacting, without an emergency brake.
        reserve = front + 2.0 + 0.85 * closing + closing * closing / 5.0
        if run[k] - other['speed'] * advance / max(0.5, v) > reserve:
            return float('inf')
        room = max(0.0, advance - 1.0)
        clear_in = (run[k] + front + 1.0) / other['speed']
        return min(sqrt(5.2 * room), room / max(0.5, clear_in))

    def merge_speed(self, other, s, v, yaw, dx, dy, box):
        """Look over the shoulder before entering an adjacent lane.

        A parallel car slightly behind us is invisible to the forward
        headway test. Compare the planned lateral movement to the other
        car's course and open a gap *before* the rectangles touch.
        """
        h = other['pose']['yaw']
        if other['speed'] < 0.8 or cos(h - yaw) < 0.94:
            return float('inf')
        c, d = cos(h), sin(h)
        gap = dx * c + dy * d
        lateral = dx * d - dy * c
        width = (self.width + box['width']) * 0.5
        if abs(lateral) > 7 or gap > 35 or gap < -55:
            return float('inf')
        if gap < 0 and abs(lateral) > width + 0.03 and other['speed'] > v + 0.2:
            return self.rear_merge_speed(other, s, v, lateral, box)
        if gap < -17:
            return float('inf')
        front = (self.length + box['length']) * 0.5
        at = other['pose']['position']
        for time in (0.45, 0.85, 1.25, 1.65, 2.05, 2.45, 2.85, 3.25):
            i = min(int(np.searchsorted(self.samples, s + v * time)), len(self.samples) - 1)
            px, py = self.coords[i] - xy(at)
            cross = d * px - c * py
            if abs(cross) > width + 0.36 or abs(cross) >= abs(lateral):
                continue
            closing = other['speed'] * time - c * px - d * py
            if -front - 1.1 < closing < front + 1.2 + 0.55 * v:
                return max(0.0, other['speed'] + (gap - front - 1.2 - 0.55 * v) / max(time, 1.25))
        return float('inf')

    def controls(self, x, y, z, v, yaw, s, actors):
        # Pure pursuit at the rear axle. All motion is integrated by Movara.
        target = self.line.interpolate(s + 2.2 + 0.39 * v)
        u, w = cos(yaw), sin(yaw)
        dx = target.x - x + self.wheelbase * 0.5 * u
        dy = target.y - y + self.wheelbase * 0.5 * w
        curvature = 2 * (dy * u - dx * w) / max(0.1, dx * dx + dy * dy)
        steer = min(1, max(-1, atan(curvature * self.wheelbase) / 0.6))
        turn = next((t for a, b, t in self.indicators if a <= s <= b), 'Off')
        speed = min(sqrt(m * m + 3.6 * max(0, a - s)) for a, b, m in self.zones if b >= s)
        speed = min(speed, sqrt(2.75 / max(abs(curvature), 0.001)))
        merging = any(a - 16 <= s <= b for a, b in self.merges)
        for other in actors:
            if other['id'] == self.entity or abs(other['pose']['position']['z'] - z) > 4:
                continue
            ox, oy = xy(other['pose']['position'])
            dx, dy = ox - x, oy - y
            gap = dx * u + dy * w
            car = other['kind'].endswith('Vehicle')
            if car and 0 < gap < 32 and abs(dx * w - dy * u) < 26:
                rectangle = other['footprint'].get('Rectangle')
                if rectangle:
                    speed = min(speed, self.crossing_speed(other, x, y, v, yaw, s, rectangle))
            if merging and car and -57 < gap < 39 and abs(dx * w - dy * u) < 10:
                rectangle = other['footprint'].get('Rectangle')
                if rectangle:
                    speed = min(speed, self.merge_speed(other, s, v, yaw, dx, dy, rectangle))
            if gap < 1 or gap > 39 or abs(dx * w - dy * u) > (6 if car else 13):
                continue
            # Look along the turning path. A pedestrian beside a crosswalk
            # may enter the bus's swept area before the front bumper arrives.
            if not car:
                vx, vy = xy(other['linear_velocity'])
                # A cyclist may clear an entire lane in half a second.
                # Leave room for one to cross in front of a turning bus,
                # including its own view of the bus's turning envelope.
                cycle = other['kind'] == 'Cyclist'
                margin = 4.6 if cycle and self.length > 6 else 2.15
                for t in (0.0, 0.28, 0.56, 0.84, 1.12, 1.40, 1.68, 1.96, 2.24):
                    at, deviation, _ = self.match(ox + vx * t, oy + vy * t, s)
                    if at < s or deviation > self.width * 0.5 + 1.05:
                        continue
                    free = at - s - self.length * 0.5 - margin
                    speed = min(speed, max(0, free * 0.65))
                    break
                continue
            at, deviation, _ = self.match(ox, oy, s)
            box = other['footprint'].get('Rectangle')
            # A car which just finished overtaking us is still close to
            # our future lane. Treating its present box as a stationary
            # obstacle makes us brake right in front of the next overtaker.
            # Until the normal headway opens, coast without accelerating.
            if box and merging:
                angle = other['pose']['yaw'] - yaw
                alignment = cos(angle)
                projected = alignment * other['speed']
                rear = 0.5 * (alignment * box['length'] + abs(sin(angle)) * box['width'])
                room = gap - self.length / 2 - rear
                if alignment > 0.98 and projected > v + 0.5 and room > 0.5:
                    if deviation < self.width * 0.5 + box['width'] * 0.5 + 0.4:
                        speed = min(speed, max(v, (room - 2.2) * 0.71))
                    continue
            if deviation > 2.32 or at < s:
                if box and at >= s - 1 and deviation < 0.6 * (box['length'] + self.length):
                    speed = min(speed, max(0, (self.occupied(other, s, at, box) - 1.45) * 0.82))
                continue
            # Centre-to-centre spacing must include the length of the
            # vehicle ahead, particularly the 12 m buses in a stopped queue.
            front = self.length / 2
            if box:
                heading = other['pose']['yaw'] - yaw
                rear = 0.5 * (abs(cos(heading)) * box['length'] + abs(sin(heading)) * box['width'])
            else:
                rear = 0.45
            clearance = front + rear + 2.2
            speed = min(speed, max(0, (at - s - clearance) * 0.71))
        return steer, turn, speed


@contextmanager
def project(server, source=None, pid=None):
    url = server.rstrip('/') + '/api/projects'
    if pid is not None:
        yield str(pid), loads(request(url + '/' + str(pid) + '/network-view'))
        return
    if source is None:
        raise ValueError('Missing source or project')
    if source.suffix == '.xodr':
        data = {'xodr': source.read_text()}
    elif source.suffix == '.json':
        data = {'project': loads(source.read_bytes())}
    else:
        raise ValueError('Use .movara.json or .xodr, or open a ZIP once and pass --project')
    meta = loads(request(url, data))
    path = url + '/' + meta['project_id']
    try:
        yield meta['project_id'], loads(request(path + '/network-view'))
    finally:
        request(path, method='DELETE')


class Driver:
    def __init__(self, ws, frame, entity=1):
        self.entity = entity
        self.ws = ws
        self.frame = frame

    def call(self, op, **params):
        tag = str(uuid4())
        self.ws.send(json.dumps(dict(type=op, request_id=tag, run_id=self.frame['run_id'], **params)))
        while True:
            message = loads(self.ws.recv(timeout=30))
            if message['type'] in ('Faulted', 'Error'):
                # The snapshot can be hundreds of kB. Report the cause even
                # when it is serialized after the entire frame.
                reason = message.get('reason') or message.get('message') or str(message)[:300]
                raise RuntimeError(f"{message['type']} at tick {message.get('tick')}: {reason}")
            if message.get('request_id') == tag:
                self.frame = message
                return message['snapshot']

    def command(self, name, **params):
        return self.call('SubmitCommand', command={name: dict(entity_id=self.entity, **params)})


@dataclass(frozen=True)
class Service:
    """Optional passenger checks. Transfers refer to zero-based dwell indices."""

    pickup: bool = False
    dropoff: bool = False
    transfer: int | None = None
    feeder: int | None = None
    outbound: str | None = None
    inbound: str | None = None


def follow(driver, path, trip, verbose=False, service=Service()):
    if not any(
        a['id'] == driver.entity and a['kind'].endswith('Vehicle')
        for a in driver.frame['snapshot']['entities']
    ):
        raise ValueError(f'Vehicle {driver.entity} must exist at the start of the selected plan')
    snapshot = driver.command('SetEgoControlMode', mode='ExternalControl')
    ego = next(a for a in snapshot['entities'] if a['id'] == driver.entity)
    model = ego.get('vehicle_model')
    box = ego['footprint']['Rectangle']
    path.entity = driver.entity
    path.length = box['length']
    path.width = box['width']
    path.wheelbase = MODELS[model][3] if model in MODELS else path.length * 0.62
    bus = model == 'HigerA10'
    doors = ['FrontRight', 'RearRight'] if bus else ['RearRight'] if model else []
    initial = None
    distance = 0.0
    worst = 0.0
    pause = None
    passed = 0
    dwells = 0
    pickup = service.pickup
    dropoff = service.dropoff
    boarded = None
    feeder = None
    alighted = None
    contacts = set()
    stop_errors = []
    last_report = -30
    # Give long itineraries the same opportunity to clear queues as
    # short ones. Controls are applied at 10 Hz, simulation steps at 20.
    for step in range(max(16000, int(10 * path.line.length / 4))):
        e = next(a for a in snapshot['entities'] if a['id'] == driver.entity)
        if e.get('alighted') is not None and alighted is None:
            alighted = e['alighted']
            assert e['doors']['fraction'][3] >= 0.95
            if verbose:
                print(trip, 'alighted', alighted, round(driver.frame['sim_time'], 2), flush=True)
        if e.get('boarded') is not None and e['boarded'] not in (feeder, boarded):
            assert e['doors']['fraction'][1 if bus else 3] >= 0.95
            if dwells == service.feeder:
                assert e['headsign'] == service.outbound
                feeder = e['boarded']
            else:
                if service.inbound:
                    assert e['headsign'] == service.inbound
                boarded = e['boarded']
            if verbose:
                print(trip, 'boarded', e['boarded'], round(driver.frame['sim_time'], 2), flush=True)
        x, y = xy(e['pose']['position'])
        speed = e['speed']
        now = driver.frame['sim_time']
        if initial is None:
            distance = path.initial_distance(x, y)
        distance, deviation, _ = path.match(x, y, distance)
        if initial is None:
            initial = distance
        worst = max(worst, deviation)
        if verbose and (now - last_report >= 10 or step == 0):
            print(
                f'{trip} {now:6.1f}s {distance - initial:6.1f}m ({x:.2f}, {y:.2f}) {speed:.2f}m/s Δ{deviation:.3f} {len(contacts)} contacts',
                flush=True,
            )
            last_report = now
        if e['motion_status'] != 'Active' or deviation > 1.55:
            raise RuntimeError((trip, now, x, y, e['motion_status'], deviation))
        if distance >= path.line.length - 4:
            if path.gates:
                raise RuntimeError(f'Unvisited stops {path.gates}')
            if pickup and boarded is None:
                raise RuntimeError(f'{trip} left without its passenger')
            if service.feeder is not None and feeder is None:
                raise RuntimeError('missed the connecting passenger')
            if dropoff and alighted is None:
                raise RuntimeError(f'{trip} missed its drop-off')
            return {
                'trip': trip,
                'model': model,
                'seconds': round(now, 2),
                'metres': round(float(distance - initial), 2),
                'max_error_m': round(float(worst), 3),
                'signals': passed,
                'stops': dwells,
                'bay_errors_m': stop_errors,
                'boarded': boarded,
                'feeder': feeder,
                'alighted': alighted,
                'ego_contacts': 0,
                'background_contacts': len(contacts),
            }
        steer, turn, target = path.controls(
            x, y, e['pose']['position']['z'], speed, e['pose']['yaw'], distance, snapshot['entities']
        )
        bay_brake = 0.0
        if path.gates:
            gate, event = path.gates[0]
            gap = gate - distance
            if isinstance(event, int):
                wait = True
                transfer = service.transfer is None or dwells == service.transfer
                if gap < 0.24 and speed < 0.01:
                    if pause is None:
                        pause = now
                        stop_errors.append(round(abs(float(gap)), 3))
                        if abs(gap) > 0.36:
                            raise RuntimeError((trip, 'stopped beyond bay', gap, now))
                        for door in doors:
                            driver.command('SetEgoDoor', door=door, open=True)
                    elif dwells == service.feeder and feeder is None:
                        if now - pause > 90:
                            raise RuntimeError((trip, 'missed the metro transfer', now, x, y))
                    elif transfer and pickup and not boarded:
                        if now - pause > 180:
                            raise RuntimeError((trip, 'passenger did not board', now, x, y))
                    elif transfer and dropoff and not alighted:
                        if now - pause > 30:
                            raise RuntimeError((trip, 'passenger did not alight', now, x, y))
                    elif (
                        now - pause >= event - 2.0
                        and e.get('doors', {}).get('requested', [False] * 4)[3]
                    ):
                        for door in doors:
                            assert e['doors']['fraction'][1 if door == 'FrontRight' else 3] > 0.99
                            driver.command('SetEgoDoor', door=door, open=False)
                    if now - pause >= event and 'doors' not in e:
                        wait = False
                        path.gates.pop(0)
                        pause = None
                        dwells += 1
            else:
                signal = next(
                    a for a in snapshot['junction_signals'] if a['junction_id'] == event.junction
                )
                wait = event.color(signal) != 'Green'
                if not wait and gap <= max(22, speed * 2.5):
                    wait = path.clearing(gate, signal, e['pose']['position']['z'], snapshot['entities'])
                if not wait and signal['phasing_scheme'] == 'TwoPhase' and gap <= 22:
                    wait = path.oncoming(gate, e['pose']['position']['z'], snapshot['entities'])
                if not wait and gap <= max(4, speed * 0.96):
                    path.gates.pop(0)
                    passed += 1
            if wait:
                if gap < -3.3:
                    raise RuntimeError((trip, 'stop overrun', gap, event, now))
                if isinstance(event, int):
                    # Command a constant-deceleration stop at the bay.
                    # A speed servo alone lags the falling speed envelope
                    # and can put the door nearly a metre past its marker.
                    room = gap - 0.07
                    if room < 0.03 or pause is not None:
                        bay_brake = max(0.5, speed / 0.1)
                    elif speed > 0 and room <= speed * (0.1 + speed / 3.2):
                        bay_brake = speed * speed / (2 * room)
                    else:
                        target = min(target, sqrt(3.2 * room))
                else:
                    target = min(target, sqrt(max(0, 3.2 * (gap - 0.26))))
        accel = max(-6.0, min(3.0, 1.75 * (target - speed)))
        if bay_brake:
            accel = min(accel, -bay_brake)
        driver.command(
            'SetEgoControl',
            control={
                'throttle': max(0.0, min(1.0, (accel + 0.0015 * speed * speed) / 3.8)),
                'brake': max(0.0, -accel / 9),
                'steer': steer,
                'reverse': False,
                'turn_signal': turn,
            },
        )
        for _ in range(2):
            snapshot = driver.call('Step')
            if contact := snapshot.get('static_contact'):
                raise RuntimeError((trip, 'static contact', contact, x, y, distance))
            for impact in snapshot['impacts']:
                if driver.entity in (impact['first'], impact['second']):
                    actors = [
                        (a['kind'], a.get('vehicle_model'), a['footprint'])
                        for a in snapshot['entities']
                        if a['id'] in (impact['first'], impact['second'])
                    ]
                    raise RuntimeError((trip, impact, actors))
                if verbose and str(impact['id']) not in contacts:
                    print(trip, 'contact', now, impact, flush=True)
                contacts.add(str(impact['id']))
    raise RuntimeError((trip, 'timeout', x, y, distance, path.gates[:1]))


def drive(server, pid, path, plan, trip, verbose=False, *, entity=1, service=Service()):
    url = server.rstrip('/') + '/api/sessions'
    frame = loads(request(url, {'project_id': pid, 'plan_index': plan, 'mode': 'lockstep', 'dt': 0.05}))
    url += '/' + frame['session_id']
    if verbose:
        print(trip, frame['session_id'], flush=True)
    try:
        # Keep the full roster until this driver has selected an ego. All
        # controller queries (including oncoming traffic) fit within 200 m.
        scope = '&ego_radius_m=200' if frame.get('ego_entity_id') in (entity, None) else ''
        with connect(
            url.replace('http', 'ws', 1) + '/ws?role=controller' + scope,
            max_size=None,
            compression=None,
            proxy=None,
        ) as ws:
            driver = Driver(ws, frame, entity)
            driver.call('GetSnapshot')
            return follow(driver, path, trip, verbose, service)
    finally:
        request(url, method='DELETE')


def stop(value):
    try:
        x, y, t = value.split(',')
        x, y, t = float(x), float(y), int(t)
        if not isfinite(x) or not isfinite(y) or t < 4:
            raise ValueError
    except ValueError:
        raise argparse.ArgumentTypeError(
            'Expect x,y,seconds with at least 4 seconds for the doors'
        ) from None
    return x, y, t


if __name__ == '__main__':
    from uuid import UUID

    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--server', default='http://127.0.0.1:8765')
    group = parser.add_mutually_exclusive_group(required=True)
    group.add_argument(
        '--source', type=FilePath, help='local .movara.json or .xodr, loaded for this run only'
    )
    group.add_argument('--project', type=UUID, help='existing server project, preserved after the run')
    parser.add_argument('--plan', type=int, default=0)
    parser.add_argument('--entity', type=int, default=1, help='vehicle present in the first snapshot')
    parser.add_argument(
        '--lanes', required=True, help='ordered driving lanes, e.g. "1:-1 1@1:-1/-2 2:-2"'
    )
    parser.add_argument('--speed-kmh', type=float, default=30, help='cruise ceiling, default 30')
    parser.add_argument('--stop', action='append', default=[], type=stop, metavar='X,Y,SECONDS')
    parser.add_argument('--verbose', action='store_true')
    args = parser.parse_args()
    if not 0 < args.speed_kmh <= 120:
        parser.error('Use a positive cruise speed up to 120 km/h')
    with project(args.server, args.source, args.project) as (pid, view):
        path = ControlledPath(view, args.lanes, args.stop, RouteRules(speed=args.speed_kmh / 3.6))
        result = drive(args.server, pid, path, args.plan, args.lanes, args.verbose, entity=args.entity)
        print(json.dumps(result, ensure_ascii=False))
