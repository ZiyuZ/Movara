"""Edit a Movara grid project and its companion scene using only the standard library."""

import argparse
import json
import random
import sys
from dataclasses import dataclass
from math import atan
from pathlib import Path
from tempfile import NamedTemporaryFile

KINDS = ('plazas', 'buildings', 'trees')


def district():
    roads = []
    for start, end, extra in (
        ([-180, -56], [180, -56], {}),
        ([-180, 56], [180, 56], {}),
        ([-72, -155], [-72, 155], {}),
        ([72, -155], [72, 155], {}),
        ([138, -190], [138, 190], {'elevation': 7, 'ramp_length': 115}),
        ([-112, 204], [112, 204], {'bend': 24}),
    ):
        roads.append(dict(id=len(roads) + 1, start=start, end=end, forward=1, reverse=1, **extra))
    return dict(version=1, grid=True, roads=roads)


def require(valid, message):
    if not valid:
        raise ValueError(message)


def number(n):
    return type(n) in (float, int) and abs(n) <= 1e8


def point(p, size=2):
    return isinstance(p, list) and len(p) == size and all(map(number, p))


def bounds(points, pad=0):
    x, y = zip(*points)
    return min(x) - pad, min(y) - pad, max(x) + pad, max(y) + pad


def overlaps(a, b):
    return a[0] <= b[2] and b[0] <= a[2] and a[1] <= b[3] and b[1] <= a[3]


@dataclass
class Street:
    key: int
    vertical: bool
    lo: float
    hi: float
    line: float
    width: float
    elevation: float
    bend: float

    def xy(self, u, v):
        return [round(z, 2) for z in ((v, u) if self.vertical else (u, v))]

    def box(self, margin=0):
        return bounds(
            [self.xy(self.lo, self.line), self.xy(self.hi, self.line)], self.width + abs(self.bend) + margin
        )

    def spans(self, streets):
        crossings = []
        for other in streets:
            if other == self or abs(other.elevation - self.elevation) >= 5:
                continue
            if not overlaps(self.box(), other.box()):
                continue
            require(
                not self.elevation
                and not self.bend
                and not other.bend
                and self.vertical != other.vertical
                and self.lo < other.line < self.hi
                and other.lo < self.line < other.hi,
                f'Roads {self.key} and {other.key} overlap outside a grid crossing',
            )
            crossings.append((other.line, 6 + other.width))
        start = self.lo
        for end, clearance in sorted(crossings) + [(self.hi, 0)]:
            require(end - clearance - start >= 10, f'Road {self.key} has insufficient junction clearance')
            yield start, end - clearance
            start = end + clearance


def layout(project):
    require(not project.keys() - {'version', 'grid', 'roads', 'models'}, 'Unknown project field')
    require(
        project['version'] == 1 and project['grid'] is True and project['roads'],
        'Expected a non-empty version 1 grid',
    )
    streets = {}
    for road in project['roads']:
        key = road['id']
        error = f'Invalid or duplicate road {key}'
        require(type(key) is int and 0 < key < 2**63 and key not in streets, error)
        require(not road.keys() - {'id', 'start', 'end', 'forward', 'reverse', 'bend', 'elevation', 'ramp_length'}, error)
        a, b = road['start'], road['end']
        require(point(a) and point(b) and (a[0] == b[0] or a[1] == b[1]), f'Expected axis-aligned road {key}')
        lanes = road['forward'], road['reverse']
        require(all(type(n) is int and 1 <= n <= 4 for n in lanes), error)
        axis = int(a[0] == b[0])
        lo, hi = sorted([a[axis], b[axis]])
        bend = road.get('bend', 0)
        z = road.get('elevation', 0)
        require(10 <= hi - lo <= 5000 and number(bend) and abs(bend) <= 0.35 * (hi - lo) and number(z), error)
        require(z == 0 or 5 <= z <= 50, error)
        ramp = road.get('ramp_length', 0)
        require(number(ramp) and (ramp == 0 or z > 0 and ramp >= 15 * z), error)
        length = hi - lo
        if bend:
            radius = (hi - lo) ** 2 / (8 * abs(bend)) + abs(bend) / 2
            require(radius >= 6 + 3.5 * (lanes[0] if bend > 0 else lanes[1]), error)
            length = 4 * radius * atan(2 * abs(bend) / length)
        require(2 * ramp <= length, error)
        streets[key] = Street(key, bool(axis), lo, hi, a[1 - axis], max(lanes) * 3.5, z, bend)
    ordered = sorted(streets.values(), key=lambda s: s.key)
    return [(s, list(s.spans(ordered))) for s in ordered]


def object_box(kind, obj):
    error = f'Invalid {kind} geometry for {obj["id"]}'
    fields = (
        {'id', 'position', 'height', 'crown_diameter'}
        if kind == 'trees'
        else {'id', 'footprint', 'elevation'}
    )
    if kind != 'plazas':
        fields.add('height')
        require(number(obj['height']) and obj['height'] > 0, error)
    require(obj.keys() == fields, error)
    if kind == 'trees':
        d = obj['crown_diameter']
        require(point(obj['position'], 3) and number(d) and d > 0, error)
        return bounds([obj['position'][:2]], d / 2)
    p = obj['footprint']
    require(number(obj['elevation']) and isinstance(p, list) and len(p) >= 3 and all(map(point, p)), error)
    require(len(set(map(tuple, p))) == len(p), error)

    def turn(a, b, c):
        return (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])

    edges = list(zip(p, p[1:] + p[:1]))
    require(any(turn(p[0], a, b) for a, b in edges), error)
    for i, (a, b) in enumerate(edges):
        for c, d in edges[i + 2 :]:
            if d != a and overlaps(bounds([a, b]), bounds([c, d])):
                require(turn(a, b, c) * turn(a, b, d) > 0 or turn(c, d, a) * turn(c, d, b) > 0, error)
    return bounds(p)


def frontage(street, spans, seed):
    if street.elevation or street.bend:
        return
    for i, (lo, hi) in enumerate(spans):
        length = hi - lo
        for side in (-1, 1):
            prefix = f'r{street.key}-{i}-{"plus" if side > 0 else "minus"}'

            def at(u, d):
                return street.xy(u, street.line + side * (street.width + d))

            # Keep the middle of a through block open to the pavement.
            square = not street.vertical and side == 1 and 0 < i < len(spans) - 1 and length >= 85
            middle = (lo + hi) / 2
            if square:
                a, b = middle - 16, middle + 16
                yield (
                    'plazas',
                    dict(
                        id=prefix + '-square',
                        elevation=0,
                        footprint=[
                            at(a, 3.1),
                            at(b, 3.1),
                            at(b, 24),
                            at(b - 4, 28),
                            at(a + 4, 28),
                            at(a, 24),
                        ],
                    ),
                )
                for row in (-1, 1):
                    for offset in (12, 19, 26):
                        yield (
                            'trees',
                            dict(
                                id=f'{prefix}-square-{row}-{offset}',
                                position=[*at(middle + row * 19, offset), 0],
                                height=9,
                                crown_diameter=5,
                            ),
                        )
            count = int(length // 23)
            for j in range(count):
                key = f'{prefix}-b{j}'
                rng = random.Random(f'{seed}-{key}')
                a, b = lo + j * length / count + 2, lo + (j + 1) * length / count - 2
                if square and a < middle + 16 and b > middle - 16:
                    continue
                front = rng.randint(10, 13)
                rear = front + rng.randint(12, 19)
                bevel = rng.choice([2, 3, 4])
                # Keep a continuous street wall, varying the courtyard side.
                outline = [at(a, front + bevel), at(a + bevel, front), at(b, front)]
                if rng.choice([True, False]):
                    outline += [at(b, rear - 6), at(b - 8, rear - 6), at(b - 8, rear)]
                else:
                    outline.append(at(b, rear))
                outline.append(at(a, rear))
                yield (
                    'buildings',
                    dict(
                        id=key,
                        elevation=0,
                        height=round(3.3 * rng.randint(2, 6), 1),
                        footprint=outline,
                    ),
                )
            count = int(length // 14)
            for j in range(count):
                key = f'{prefix}-t{j}'
                rng = random.Random(f'{seed}-{key}')
                u = lo + (j + 0.5) * length / count
                yield (
                    'trees',
                    dict(
                        id=key,
                        position=[*at(u, 6), 0],
                        height=rng.randint(6, 10),
                        crown_diameter=rng.choice([4, 4.5, 5]),
                    ),
                )


def populate(project, scene, excluded=(), fill=True):
    roads = layout(project)
    occupied = [(f'road {s.key}', s.box(3)) for s, _ in roads]
    ids = set()
    seed = scene['seed']
    require(type(seed) is int and number(seed), 'Invalid seed')
    for kind in KINDS:
        for obj in scene[kind]:
            key = obj['id']
            require(isinstance(key, str) and key.strip() and key not in ids, f'Invalid or duplicate ID {key}')
            box = object_box(kind, obj)
            for name, other in occupied:
                require(not overlaps(box, other), f'{key} conflicts with {name}')
            ids.add(key)
            occupied.append((key, box))
    if fill:
        for street, spans in roads:
            for kind, obj in frontage(street, spans, seed):
                key = obj['id']
                if key in ids or key in excluded:
                    continue
                box = object_box(kind, obj)
                if any(overlaps(box, other) for _, other in occupied):
                    continue
                scene[kind].append(obj)
                occupied.append((key, box))
                ids.add(key)
    return scene


def blank(seed):
    return dict(seed=seed, streetscape=True, bridges=True, plazas=[], buildings=[], trees=[])


def apply(project, scene, edits):
    require(isinstance(edits, list) and edits, 'Expected a non-empty array of edits')
    original = populate(project, blank(scene['seed']))
    defaults = {obj['id']: obj for kind in KINDS for obj in original[kind]}
    touched = set()
    for edit in edits:
        kind, key = edit['kind'], edit['id']
        require(kind in (*KINDS, 'roads'), f'Unknown kind {kind}')
        items = (project if kind == 'roads' else scene)[kind]
        current = next((obj for obj in items if obj['id'] == key), None)
        fields = edit.keys() - {'kind', 'id'}
        require(
            len(fields) == 1 and fields <= {'add', 'set', 'move', 'delete'},
            'Specify add, set, move or delete',
        )
        action = next(iter(fields))
        value = edit[action]
        if kind != 'roads':
            touched.add(key)
        if action in ('add', 'set'):
            require(isinstance(value, dict) and 'id' not in value, 'Expected fields without id')
        if action == 'add':
            require(current is None, f'Already exists: {key}')
            items.append(dict(id=key, **value))
            continue
        require(current is not None, f'Unknown ID {key}')
        if action == 'delete':
            require(value is True, 'Expected delete: true')
            items.remove(current)
        elif action == 'set':
            current.update(value)
        else:
            require(point(value), 'Expected [dx, dy]')
            if kind == 'roads':
                points = [current['start'], current['end']]
            elif kind == 'trees':
                points = [current['position']]
            else:
                points = current['footprint']
            for p in points:
                p[0] += value[0]
                p[1] += value[1]
    # Only exact matches to the previous layout may follow edited roads.
    # Missing defaults represent intentional removals, including earlier edits.
    removed = defaults.keys() - {obj['id'] for kind in KINDS for obj in scene[kind]}
    for kind in KINDS:
        scene[kind] = [obj for obj in scene[kind] if obj['id'] in touched or defaults.get(obj['id']) != obj]
    populate(project, scene, removed)


def save(path, data):
    lines = []
    for name, value in data.items():
        if isinstance(value, list) and value:
            body = '[\n    ' + ',\n    '.join(json.dumps(row, ensure_ascii=False) for row in value) + '\n  ]'
        else:
            body = json.dumps(value, ensure_ascii=False)
        lines.append(f'  {json.dumps(name)}: {body}')
    path.parent.mkdir(parents=True, exist_ok=True)
    with NamedTemporaryFile(dir=path.parent, delete=False, mode='w', encoding='utf-8', newline='\n') as out:
        out.write('{\n' + ',\n'.join(lines) + '\n}\n')
    Path(out.name).replace(path)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('project', type=Path)
    commands = parser.add_subparsers(dest='command', required=True)
    init = commands.add_parser('init', help='Create a new district')
    init.add_argument('--seed', type=int, default=7)
    commands.add_parser('validate', help='Check geometry and clearance without writing files')
    commands.add_parser('generate', help='Fill empty sites on an existing grid')
    modify = commands.add_parser('apply', help='Apply an array of edits from JSON file or stdin')
    modify.add_argument('edits', nargs='?', type=Path)
    args = parser.parse_args()
    path = args.project
    try:
        require(path.name.endswith('.movara.json'), 'Expected *.movara.json')
        companion = path.with_name(path.name.removesuffix('.movara.json') + '.scene.json')
        if args.command == 'init':
            require(not path.exists() and not companion.exists(), 'Project or scene already exists')
            project = district()
            scene = blank(args.seed)
        else:
            project = json.loads(path.read_text(encoding='utf-8-sig'))
            scene = (
                blank(7)
                if args.command == 'generate' and not companion.exists()
                else json.loads(companion.read_text(encoding='utf-8-sig'))
            )
        flags = {'asphalt', 'streetscape', 'bridges'}
        require(not scene.keys() - flags - {'seed', *KINDS}, 'Unknown scene field')
        require(all(isinstance(scene.get(flag, False), bool) for flag in flags), 'Invalid scene option')
        scene.setdefault('seed', 0)
        for kind in KINDS:
            require(isinstance(scene.setdefault(kind, []), list), f'Expected array of {kind}')
        if args.command == 'apply':
            populate(project, scene, fill=False)
            edits = args.edits.read_text(encoding='utf-8-sig') if args.edits else sys.stdin.read()
            apply(project, scene, json.loads(edits))
        else:
            populate(project, scene, fill=args.command != 'validate')
        if args.command in ('init', 'apply'):
            save(path, project)
        if args.command != 'validate':
            save(companion, scene)
        print(json.dumps(dict(roads=len(project['roads']), **{kind: len(scene[kind]) for kind in KINDS})))
    except (KeyError, TypeError, ValueError, OSError, AttributeError, IndexError) as exc:
        parser.error(str(exc))


if __name__ == '__main__':
    main()
