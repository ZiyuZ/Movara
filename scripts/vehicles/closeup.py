"""Optional near-field geometry. All coordinates are metres in bind space.

Use the base model's material palette, door transforms, axles and lamp channels.
Additional rigid trim is batched with the part that carries it. A rear wheel
reuses the corresponding front-wheel mesh, including the tyre and rotor.
"""

from math import cos, exp, pi, sin

import numpy as np
from geometry import angular, mix


def wheel(m, x, y, z, s, rim, w, spokes, truck):
    """Turn the sidewalls, grooves, rotor and hub around the axle."""
    m.material('Rubber', '26292c', 0.73)
    m.material('Groove', '0c1013', 0.9)
    m.material('Rotor', '858783', 0.41, 0.72)
    m.material('Milled', 'dce1e5', 0.17, 0.76)
    machined = m.name in ('Su7', 'ModelY', 'QinPlusEV', 'Gl8', 'Xingyuan')
    alloy = 'Satin' if machined else 'Alloy'
    sectors = 56 if truck else 48

    def turn(mat, profile, count=sectors):
        m.barrel(mat, x, y, z, [(r, s * w * h) for r, h in profile], count)

    # Four wide drainage grooves sit below the actual rolling radius.
    side = [
        (rim, 0.91),
        (rim + 0.012, 0.984),
        (y * 0.834, 1.01),
        (y * 0.90, 1.006),
        (y * 0.956, 0.941),
        (y * 0.986, 0.846),
        (y, 0.752),
    ]
    tread = [(r, -a) for r, a in side]
    for t in (-0.519, -0.176, 0.176, 0.519):
        tread += [
            (y, t - 0.051),
            (y - 0.001, t - 0.04),
            (y - 0.008, t - 0.032),
            (y - 0.008, t + 0.032),
            (y - 0.001, t + 0.04),
            (y, t + 0.051),
        ]
    turn('Tire', tread + side[::-1])
    for r, h in ((rim + 0.018, 1.00), (y * 0.913, 1.006)):
        turn('Rubber', [(r - 0.002, h - 0.01), (r, h + 0.012), (r + 0.002, h - 0.01)])
    # A pair of staggered siping rings across the rounded shoulders.
    for sign in [-1, 1]:
        for i in range(sectors):
            a = (i + (0.5 if sign > 0 else 0)) * 2 * pi / sectors
            row = []
            for r, h, shift in [
                (y * 0.924, 0.995, 0),
                (y * 0.959, 0.946, 0.026),
                (y * 0.985, 0.859, 0.052),
                (y, 0.746, 0.071),
            ]:
                row.append(
                    [
                        (x + r * cos(a + shift + b), y + r * sin(a + shift + b), z + w * sign * h)
                        for b in (0, 0.012)
                    ]
                )
            m.grid(row, 'Groove')
    turn('Gasket', [(0, -0.86), (rim * 0.92, -0.86), (rim * 0.94, 0.908), (0, 0.82)])
    turn(
        'Milled',
        [(rim * 0.91, 0.933), (rim * 0.967, 1.02), (rim * 1.015, 1.02), (rim * 1.048, 0.951)],
    )
    turn(
        'Rotor',
        [(rim * 0.262, 0.874), (rim * 0.356, 0.893), (rim * 0.802, 0.893), (rim * 0.803, 0.844)],
    )
    for k in [0.414, 0.63, 0.756]:
        turn('Satin', [(rim * k, 0.898), (rim * k + 0.0016, 0.898)])
    for a in angular(24)[:-1]:
        for ring, t in ((0.618, a), (0.73, a + 0.064)):
            m.barrel(
                'Gasket',
                x + rim * ring * cos(t),
                y + rim * ring * sin(t),
                z,
                [(0, s * w * 0.9), (0.004, s * w * 0.9)],
                6,
            )
    count = 10 if truck else spokes
    for k in range(count):
        offset = (k + 0.5) * 2 * pi / count

        def p(r, t, h, angle=offset):
            angle += s * t * pi / count
            return (x + rim * r * cos(angle), y + rim * r * sin(angle), z + s * w * h)

        if truck:
            m.oval('Gasket', p(0.717, 0, 1.017), (0.032, 0.032, 0.009), 10)
        else:
            # Curved cast spokes, with folded edges and a second milled
            # face on the two-tone rims. Preserve each model's spoke count.
            rows = []
            for r, l, h, b in [
                (0.215, -0.55, 0.31, 1.02),
                (0.423, -0.48, 0.25, 1.061),
                (0.665, -0.391, 0.34, 1.082),
                (0.871, -0.325, 0.67, 1.031),
                (0.965, -0.32, 0.72, 1),
            ]:
                rows.append(
                    [
                        p(r, l, 0.922),
                        p(r, l, b - 0.03),
                        p(r, l + 0.07, b),
                        p(r, h - 0.07, b),
                        p(r, h, b - 0.03),
                        p(r, h, 0.922),
                    ]
                )
            m.grid(rows, alloy, (0, 0, s))
            m.grid(
                [
                    [p(r, t, b), p(r, t + a, b)]
                    for r, t, b, a in [
                        (0.29, -0.31, 1.049, 0.214),
                        (0.584, -0.32, 1.096, 0.23),
                        (0.74, -0.27, 1.081, 0.28),
                        (0.93, -0.229, 1.04, 0.41),
                    ]
                ],
                'Milled' if machined else 'PCB',
                (0, 0, s),
            )
            if machined:
                m.grid(
                    [
                        [p(r, t, h), p(r, t + 0.092, h)]
                        for r, t, h in [
                            (0.444, 0.078, 1.073),
                            (0.697, 0.29, 1.09),
                            (0.927, 0.56, 1.04),
                        ]
                    ],
                    'Milled',
                    (0, 0, s),
                )
    if truck:
        turn(
            'Milled',
            [
                (rim * 0.24, 1.16),
                (rim * 0.46, 1.16),
                (rim * 0.58, 0.981),
                (rim * 0.87, 0.98),
                (rim * 0.95, 1),
            ],
        )
    turn('Alloy', [(0, 1.17), (rim * 0.265, 1.17), (rim * 0.321, 1.152), (rim * 0.369, 0.961)])
    turn('Satin', [(0, 1.184), (rim * 0.13, 1.184), (rim * 0.153, 1.162)], 24)
    turn('Milled', [(rim * 0.124, 1.19), (rim * 0.14, 1.19)], 24)
    for angle in angular(10 if truck else 5)[:-1]:
        r = rim * (0.42 if truck else 0.233)
        a, b = x + r * cos(angle), y + r * sin(angle)
        m.barrel('Gasket', a, b, z, [(0, s * w * 1.18), (0.015, s * w * 1.18)], 10)
        m.barrel(
            'Rotor', a, b, z, [(0, s * w * 1.212), (0.009, s * w * 1.212), (0.01, s * w * 1.176)], 6
        )
    m.barrel(
        'Gasket',
        x + rim * 0.851,
        y,
        z,
        [(0.005, s * w * 0.88), (0.005, s * w * 1.07), (0, s * w * 1.07)],
        7,
    )


def bonnet(m, front, a, b):
    # Preserve the windscreen, beltline and end cap exactly. The creases
    # fade smoothly into those boundaries, even on the short MPV bonnet.
    def surf(t, r):
        x = mix(a, b, t)
        ridge = 0.62 + 0.12 * t
        amplitude = (0.022 if m.fast else 0.014) if front > 0 else 0.009
        u = abs(r)
        fold = exp(-(((u - ridge) / 0.094) ** 2)) - 0.44 * exp(-(((u - ridge + 0.152) / 0.11) ** 2))
        high = m.shoulder(x) + 0.045 * (1 - r * r) + amplitude * fold * sin(pi * t) ** 1.2
        return x, high, r * (m.width(x) - 0.046)

    m.grid(
        [[surf(t, r) for r in np.linspace(-1, 1, 45)] for t in np.linspace(0, 1, 20)],
        m.body,
        (0, 1, 0),
    )
    if abs(b - a) < 0.14:
        return
    for s in [-1, 1]:
        m.pipe('Gasket', [surf(t, s * (0.891 - 0.124 * t)) for t in np.linspace(0, 1, 15)], 0.0029)
        if front > 0:
            m.pipe('Gasket', [surf(0.033, s * r) for r in np.linspace(0, 0.88, 16)], 0.0035)
    if front < 0 and m.fast:
        m.grid(
            [
                [surf(0.91, r) for r in np.linspace(-0.84, 0.84, 25)],
                [
                    (x - 0.021, y + 0.016, z)
                    for x, y, z in [surf(0.976, r) for r in np.linspace(-0.84, 0.84, 25)]
                ],
                [surf(1, r) for r in np.linspace(-0.84, 0.84, 25)],
            ],
            m.body,
            (0, 1, 0),
        )


def glazing(m, sign, surf, w):
    def path(t1, t2, r1, r2, bias=0.007):
        points = []
        for f in np.linspace(0.0, 1.0, 13):
            x, y, z = surf(mix(t1, t2, f), mix(r1, r2, f))
            points.append((x + sign * bias, y + bias, z))
        return points

    for s in [-1, 1]:
        m.pipe('Gasket', path(0.08, 0.935, s * w, s * w), 0.006)
    if sign == 1:
        for r in [-0.804, 0.047]:
            blade = path(0.102, 0.149, r, r + 0.704, 0.009)
            m.pipe('Gasket', blade, 0.009)
            m.pipe('PCB', path(0.102, 0.149, r, r + 0.704, 0.016), 0.005)
            m.beam('Gasket', path(0.039, 0.039, r + 0.61, r + 0.61, 0.01)[0], blade[6], 0.015)
            m.box('Satin', blade[6], (0.027, 0.028, 0.065), bevel=0.008)
        m.pipe('Gasket', path(0.773, 0.927, 0.0, 0.0, -0.048), 0.017)
        m.oval('Gasket', path(0.846, 0.846, 0.0, 0.0, -0.026)[0], (0.047, 0.057, 0.084))
    else:
        for t in np.linspace(0.18, 0.81, 10):
            m.pipe('674d42', path(t, t, -w + 0.039, w - 0.039, 0.0027), 0.00155, 4)
        if m.high and m.name != 'ModelY':
            blade = path(0.17, 0.126, -0.48, 0.41, 0.012)
            m.pipe('Gasket', blade, 0.01)
            m.beam('PCB', path(0.073, 0.073, 0, 0, 0.012)[0], blade[6], 0.019)


def door_trim(m, s, lo, hi, x, y, z):
    # These meshes are authored inside the swinging/sliding joint.
    if not m.frameless:
        m.oval('Satin', (x, y - 0.009, s * (z - 0.006)), (0.104, 0.036, 0.012))
    m.box('PCB', (x + 0.054, y, s * (z + 0.018)), (0.004, 0.015, 0.004))
    m.box('Satin', (x - 0.056, y, s * (z + 0.018)), (0.021, 0.008, 0.004), bevel=0.002)
    middle = (lo + hi) / 2
    inside = m.width(middle) - 0.137
    m.box('Cabin', (middle, y - 0.314, s * inside), (0.58 * (hi - lo), 0.089, 0.082), bevel=0.026)
    m.box(
        'Gasket',
        (middle, y - 0.275, s * (inside - 0.012)),
        (0.49 * (hi - lo), 0.022, 0.061),
        bevel=0.009,
    )
    m.box('Satin', (middle, y - 0.102, s * (inside - 0.014)), (0.24, 0.016, 0.041), bevel=0.007)
    m.box(
        'Chrome',
        (middle + 0.064, y - 0.028, s * (inside + 0.002)),
        (0.116, 0.012, 0.027),
        bevel=0.006,
    )
    m.box(
        'a82c1b',
        (lo + 0.047, m.sill + 0.155, s * (m.width(lo + 0.047) - 0.104)),
        (0.053, 0.029, 0.009),
    )
    m.box('Gasket', (middle, m.sill + 0.087, s * (m.w - 0.096)), (0.69 * (hi - lo), 0.021, 0.054))
    if m.name in ('Gl8', 'Passat', 'CaoCao60', 'LavidaTaxi'):
        m.pipe('Alloy', [m.skin(u, 0.145, s, 0.003) for u in np.linspace(lo, hi, 14)], 0.006)


def fittings(m):
    from fascia import Face

    for f in (-1, 1):
        end = Face(m, f)
        for side in [-1, 1]:
            # Parking sensors and a reflective bezel. Both sit below the
            # lamp channels, so indicators remain independently addressable.
            for r in [0.44, 0.762]:
                x, y, z = end.point(side * r, 0.305, 0.019)
                m.oval('Satin', (x, y, z), (0.009, 0.013, 0.013), 10)
                m.oval('PCB', (x + f * 0.006, y, z), (0.006, 0.009, 0.009), 8)
            if f == -1:
                end.strip(
                    'RedLens',
                    0.679 * side,
                    0.896 * side,
                    (0.187, 0.222),
                    (0.218, 0.266),
                    offset=0.021,
                )
    for s in (-1, 1):
        for axle in m.axles:
            edge = [
                (axle + (m.arch + 0.009) * cos(t), m.p.tire + (m.arch + 0.009) * sin(t))
                for t in np.linspace(0.05, pi - 0.05, 32)
            ]
            points = [(x, y, s * (m.width(x) - 0.018)) for x, y in edge]
            m.pipe('Gasket', points, 0.013 if m.high else 0.008)
        # Body-colour thresholds over a dark backing. Leave actual openings
        # between the sills and the door that swings above them.
        x1, x2 = m.axles[1] + m.arch + 0.05, m.axles[0] - m.arch - 0.05
        for color, length, offset, h in [
            ('Gasket', 1.0, 0.053, 0.055),
            ('Satin', 0.92, 0.061, 0.027),
            ('Alloy', 0.75, 0.074, 0.01),
        ]:
            m.box(
                color,
                ((x1 + x2) / 2, m.sill - 0.012, s * (m.w - offset)),
                ((x2 - x1) * length, h, 0.088),
                bevel=0.005,
            )
    # Flush console with cup-holder wells and seat stitching visible through
    # open doors. Reuse cabin materials to avoid additional shader variants.
    for x in (0.11, 0.28):
        loop = [(m.p.driver + x + 0.063 * cos(a), 0.544, 0.062 * sin(a)) for a in angular(16)]
        m.pipe('Satin', loop, 0.005)
        m.oval('Gasket', (m.p.driver + x, 0.543, 0), (0.06, 0.004, 0.06), 10)
    for z in [-m.w * 0.447, m.w * 0.447]:
        for s in [-1, 1]:
            m.pipe(
                '555558',
                [(m.p.driver + x, m.h - 0.929, z + 0.141 * s) for x in [-0.125, 0.014, 0.20]],
                0.0035,
            )
        m.box(
            '953127', (m.p.driver - 0.122, m.h - 0.90, z * 0.51), (0.056, 0.061, 0.034), bevel=0.008
        )
        m.box('Cabin', (m.p.driver - 0.122, m.h - 0.927, z * 0.51), (0.063, 0.1, 0.04), bevel=0.01)


def transit(m):
    amber = 'e4b24c'
    for s in (-1, 1):
        for x in np.linspace(-3.761, 3.36, 14):
            m.box('27323a', (x, 2.201, s * 0.412), (0.059, 0.055, 0.06), bevel=0.009)
            m.pipe('353f45', [(x, 2.196, s * 0.412), (x, 2.06, s * 0.412)], 0.015)
            m.pipe(
                amber,
                [
                    (x - 0.061, 1.977, s * 0.412),
                    (x, 2.066, s * 0.412),
                    (x + 0.061, 1.977, s * 0.412),
                    (x + 0.052, 1.95, s * 0.412),
                    (x - 0.052, 1.95, s * 0.412),
                    (x - 0.061, 1.977, s * 0.412),
                ],
                0.013,
            )
        for x in [-4.92, -3.48, -1.645, 0.206, 2.122, 3.548]:
            m.box('Gasket', (x, 0.384, s * 1.277), (0.175, 0.072, 0.021), bevel=0.009)
            m.box('efab31', (x, 0.386, s * 1.291), (0.132, 0.043, 0.013), bevel=0.006)
            m.box('beb1a0', (x, 0.41, s * 1.292), (0.112, 0.006, 0.013))
        for x in (-4.902, -3.606, -1.524, 0.144, 2.326, 3.607):
            m.box('38444e', (x, 0.612, s * 1.277), (0.01, 0.524, 0.012))
            for y in [0.44, 0.797]:
                m.box('Alloy', (x + 0.02, y, s * 1.283), (0.024, 0.012, 0.008))
        for x in (-3.59, -2.07, -0.59):
            z = 0.412 * s
            m.pipe(
                'Gasket',
                [(x + 0.33 * cos(a), 3.297, z + 0.33 * sin(a)) for a in angular(24)],
                0.011,
            )
            for a in angular(16)[:-1]:
                m.beam(
                    'Alloy', (x, 3.308, z), (x + 0.336 * cos(a), 3.306, z + 0.336 * sin(a)), 0.011
                )
            m.oval('Alloy', (x, 3.31, z), (0.061, 0.013, 0.061), 10)
        # Seat-top grab bars, set away from the sliding door leaves.
        for x in (-4.528, -3.747, -3.06, -2.35, -1.652, 0.37, 1.11, 1.89, 2.79, 3.41):
            h = 1.056 if x < -1.7 or x > 2.5 else 0.707
            m.pipe(
                amber,
                [
                    (x - 0.238, h + t, s * (0.879 + q))
                    for q, t in [
                        (-0.143, 0.517),
                        (-0.143, 0.614),
                        (-0.12, 0.63),
                        (0.12, 0.63),
                        (0.143, 0.614),
                        (0.143, 0.517),
                    ]
                ],
                0.014,
            )
    for x in (4.302, -0.662):
        m.box('Gasket', (x, 0.363, 0.964), (1.24, 0.047, 0.549))
        for j in range(9):
            m.box('535b60', (x, 0.39, 0.746 + j * 0.055), (1.173, 0.01, 0.028))
        m.box('efd33b', (x, 0.387, 1.231), (1.19, 0.012, 0.043))
    # Ticket terminal and stop request buttons.
    m.pipe(amber, [(3.661, 0.364, 0.457), (3.661, 2.215, 0.457)], 0.019)
    m.box('Gasket', (3.697, 1.266, 0.486), (0.134, 0.357, 0.247), bevel=0.041)
    m.box('728d93', (3.766, 1.328, 0.486), (0.012, 0.123, 0.19))
    m.box('39b6b2', (3.765, 1.184, 0.486), (0.011, 0.071, 0.134))
    for x in (-1.2, 0.31):
        m.box(amber, (x, 1.223, 0.472), (0.083, 0.18, 0.057), bevel=0.024)
        m.box('b84222', (x, 1.223, 0.51), (0.061, 0.06, 0.033), bevel=0.016)
