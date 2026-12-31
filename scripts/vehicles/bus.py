"""Higer A10 low-entry bus. Twin doors slide clear of the two landings."""

from math import cos, pi, sin, sqrt

import numpy as np
from components import chair, driver, number, plate, wheels
from dimensions import MODELS
from geometry import Model, label

white = 'dce6e9'
blue = '1c99ad'
navy = '203541'
mint = '70c5b5'


def narrow(m, side, x, y, w, h, material):
    m.grid(
        [[(x + side * a * w * 0.5, y + b * h * 0.5, side * 1.28) for a in (-1, 1)] for b in (1, -1)],
        material,
        (0, 0, side),
    )


def glazing(m, s, left, right):
    n = max(1, round((right - left) / 1.4))
    for i in range(n):
        w = (right - left) / n
        x = left + (i + 0.5) * w
        m.box('Gasket', (x - w * 0.5, 1.86, s * 1.222), (0.065, 2.076, 0.092))
        # Window bands with opening lights, rubber framing and register rail.
        m.box('DarkGlass', (x, 1.06, s * 1.266), (w - 0.02, 0.395, 0.014))
        m.box('DarkGlass', (x, 2.69, s * 1.266), (w - 0.02, 0.29, 0.014))
        m.box('MI_Glass', (x, 1.895, s * 1.27), (w - 0.058, 1.231, 0.009))
        m.box('Satin', (x, 2.216, s * 1.276), (w - 0.058, 0.025, 0.012))
        m.box('Gasket', (x + 0.15, 2.37, s * 1.279), (0.033, 0.313, 0.016))
    m.box(white, ((left + right) / 2, 2.945, s * 1.245), (right - left, 0.236, 0.059))
    m.box(blue, ((left + right) / 2, 2.859, s * 1.274), (right - left, 0.046, 0.007))
    m.box(mint, ((left + right) / 2, 2.818, s * 1.273), (right - left, 0.029, 0.012))


def opening(m, x, front):
    slot = 'FrontRight' if front else 'RearRight'
    for sign in [-1, 1]:
        c = x + sign * 0.304
        with m.joint(
            slot + ('A' if sign > 0 else 'B'),
            (c, 1.325, 1.238),
            movaraDoor={'slot': slot, 'kind': 'plug', 'offset': [sign * 0.586, 0.0, 0.123]},
        ):
            m.box('Gasket', (c, 0.405, 1.24), (0.603, 0.284, 0.059))
            for i in [-1, 1]:
                m.box('Gasket', (c + i * 0.273, 1.494, 1.235), (0.055, 2.09, 0.078))
                m.box('MI_Glass', (c, 1.45 + i * 0.462, 1.249), (0.501, 0.87, 0.017))
            m.box('Gasket', (c, 1.45, 1.242), (0.602, 0.071, 0.078))
            m.box('Gasket', (c, 2.441, 1.24), (0.606, 0.224, 0.071))
            m.box(mint, (c, 0.492, 1.284), (0.595, 0.055, 0.01))
            m.box('e0be4a', (c, 1.35, 1.197), (0.035, 0.92, 0.043))
        m.box('Gasket', (x + sign * 0.637, 1.469, 1.213), (0.061, 2.397, 0.117))
        m.box('dcb04b', (x + sign * 0.68, 1.288, 1.076), (0.044, 1.91, 0.047))
    m.box('DarkGlass', (x, 2.71, 1.236), (1.292, 0.34, 0.077))
    m.box(white, (x, 2.945, 1.245), (1.33, 0.236, 0.059))
    m.box(blue, (x, 2.859, 1.274), (1.33, 0.046, 0.007))
    m.box('Cabin', (x, 0.263, 0.943), (1.287, 0.066, 0.57))
    m.box('e4b345', (x, 0.318, 1.195), (1.285, 0.035, 0.05))
    narrow(m, 1, x, 2.691, 0.54, 0.145, 'Boarding' if front else 'Alighting')


def side(m, s, a, b, axles):
    glazing(m, s, a, b)
    coords = list(np.linspace(a, b, max(4, round((b - a) * 4))))
    for axle in axles:
        coords.extend(
            axle + 0.555 * cos(t) for t in np.linspace(0, pi, 20) if a < axle + 0.555 * cos(t) < b
        )
        coords.extend(q for q in [axle - 0.58, axle + 0.58] if a < q < b)
    coords.sort()
    low = []
    for x in coords:
        d = min(abs(x - c) for c in axles)
        low.append(0.48 + sqrt(max(0, 0.555**2 - d * d)) if d <= 0.555001 else 0.234)
    for start, end, mat in [(0, 0.14, mint), (0.14, 0.39, blue), (0.39, 0.89, white), (0.89, 1, blue)]:
        m.grid(
            [
                [(x, y + (1.18 - y) * t, s * (1.268 + 0.005 * t)) for x, y in zip(coords, low)]
                for t in (start, end)
            ],
            mat,
            (0, 0, s),
        )
    for x in np.arange(a + 0.15, b - 0.075, 0.968):
        if min(abs(x - c) for c in axles) < 0.592:
            continue
        m.box('526b77', (x, 0.68, s * 1.274), (0.009, 0.75, 0.004))
        m.box('f3a73e', (x + 0.049, 0.35, s * 1.276), (0.072, 0.032, 0.009))


def end(m, s):
    def face(y, z, w, h, mat, d=0.012, *, lamp=None):
        pts = [
            [
                (s * (5.223 - (i / 1.275) ** 4 * 0.124 + d), y + j * h / 2, i)
                for i in np.linspace(z + s * w * 0.5, z - s * w * 0.5, 15)
            ]
            for j in [1.0, 0, -1.0]
        ]
        if lamp:
            m.lens(lamp, mat, pts, (s, 0, 0))
        else:
            m.grid(pts, mat, (s, 0, 0))

    def mask(t0, t1, width0, width1, material):
        m.grid(
            [
                [(s * (5.238 - 0.124 * k**4), t, k * w) for k in np.linspace(-1, 1, 24)]
                for t, w in ((t0, width0), (t1, width1))
            ],
            material,
            (s, 0, 0),
        )

    # Hollow surround so the windscreen looks into the cabin even from
    # the driver's seat. The two columns carry the display above the glass.
    sill = 1.295 if s > 0 else 1.402
    mask(0.26, sill, 1.23, 1.234, white)
    mask(2.533, 2.89, 1.222, 1.225, 'Gasket')
    mask(2.89, 3.05, 1.228, 1.234, white)
    face((sill + 2.55) * 0.5, 0, 2.29, 2.555 - sill, 'MI_Glass', 0.021)
    for side in (-1, 1):
        face(1.918, side * 1.187, 0.113, 1.26, 'Gasket', 0.015)
    face(2.686, 0, 1.96, 0.265, 'Route', 0.037)
    for side in [-1, 1]:
        m.oval('Lens', (5.138 * s, 2.88, side * 1.02), (0.066, 0.039, 0.071))
        m.box(white, (s * 5.036, 1.628, side * 1.201), (0.18, 2.806, 0.132), bevel=0.079)
    if s > 0:
        face(1.127, 0, 2.358, 0.391, 'DarkGlass', 0.019)
        face(1.054, 0, 0.533, 0.088, 'BusMark', 0.048)
        face(0.941, 0, 1.272, 0.037, blue, 0.034)
        face(0.325, 0, 2.31, 0.122, blue, 0.031)
        for a in [-1, 1]:
            arm = (4.68, 2.743, a * 1.167)
            m.beam('Gasket', arm, (5.15, 2.709, a * 1.493), 0.052)
            m.beam('Gasket', (5.15, 2.709, a * 1.493), (5.18, 2.23, a * 1.502), 0.049)
            m.box('Gasket', (5.169, 2.2, a * 1.513), (0.106, 0.444, 0.203), bevel=0.047)
            m.box('Mirror', (5.11, 2.2, a * 1.513), (0.026, 0.404, 0.178))
            m.beam('Gasket', (5.273, 1.285, a * 0.37), (5.253, 1.71, a * 0.8), 0.029)
            m.beam('Gasket', (5.238, 1.401, a * 0.748), (5.238, 1.99, a * 0.814), 0.026)
            m.grid(
                [
                    [
                        (5.26 - (k / 1.275) ** 4 * 0.131, y + (0.139 if j else 0), a * k)
                        for k, y in [(0.543, 0.573), (0.881, 0.639), (1.195, 0.796)]
                    ]
                    for j in [1, 0]
                ],
                'Gasket',
                (1, 0, 0),
            )
            for i in range(3):
                face(0.679 + 0.044 * i, (0.776 + 0.132 * i) * a, 0.094, 0.09, 'Lens', 0.043, lamp='LowBeam')
            face(
                0.529, 1.06 * a, 0.172, 0.061, 'Lens', 0.032, lamp='LeftSignal' if a < 0 else 'RightSignal'
            )
        number(m, 5.265, 0.516, True)
    else:
        face(1.061, 0, 2.251, 0.731, 'DarkGlass', 0.031)
        face(1.267, 0, 0.56, 0.104, 'BusMark', 0.053)
        face(0.627, 0, 2.25, 0.043, blue, 0.027)
        for j in range(4):
            face(0.857 + j * 0.057, 0, 1.334, 0.017, 'Satin', 0.055)
        for a in (-1, 1):
            face(1.078, a * 1.105, 0.166, 0.773, 'RedLens', 0.086)
            for h, mat, key in [
                (1.259, 'RedLens', 'Brake'),
                (1.032, 'Lens', 'LeftSignal' if a < 0 else 'RightSignal'),
                (0.931, 'Lens', 'Reverse'),
                (0.79, 'RedLens', 'Tail'),
            ]:
                face(h, a * 1.106, 0.121, 0.084 if mat == 'Lens' else 0.14, mat, 0.103, lamp=key)
        face(2.964, 0, 0.562, 0.043, 'RedLens', 0.033, lamp='Stop')
        number(m, -5.274, 0.458, False)


def build(route='城 市 公 交', *, detail=False):
    m = Model('HigerA10', MODELS['HigerA10'], detail=detail)
    plate(m, '苏E01837D')
    m.texture('BusMark', label('H I G E R', '172531', 'edf0ef', 62, True))
    m.texture('Transit', label('苏 州 公 交', 'dce6e9', '135c67', 94))
    m.texture('Route', label(route, '101519', 'eebb68', 84), emission=0.77)
    m.texture('Boarding', label('上 车   ▶', '195443', 'ffffff', 71))
    m.texture('Alighting', label('下 车   ◀', '8b3e31', 'ffffff', 71))
    body(m)
    m.export()


def body(m):
    """Share the A10 shell, door rig, lighting and interior across liveries."""
    axles = (3.015, -2.685)
    m.box('Gasket', (0, 0.245, 0), (10.28, 0.129, 1.98))
    m.box('Satin', (0, 0.329, 0), (10.29, 0.054, 1.974))
    m.box('Cabin', (-3.476, 0.661, 0), (3.347, 0.629, 2.106))
    m.box(white, (0, 3.025, 0), (10.276, 0.137, 2.47), bevel=0.06)
    for s in [-1, 1]:
        m.box(white, (-0.096, 3.118, 0.937 * s), (9.913, 0.112, 0.348), bevel=0.055)
        for x in axles:
            row = [(x + 0.555 * cos(t), 0.48 + 0.555 * sin(t), s * 1.241) for t in np.linspace(0, pi, 19)]
            m.grid([row, [(i, j, 0.769 * s) for i, j, k in row]], 'Gasket')
            m.pipe('Satin', row, 0.052)
            m.box('Cabin', (x, 0.747, s * 0.962), (1.133, 0.608, 0.354))
        if s < 0:
            side(m, s, -4.989, 4.989, axles)
            narrow(m, s, 1.193, 0.809, 1.51, 0.306, 'Transit')
            narrow(m, s, 1.206, 2.654, 1.901, 0.24, 'Route')
        else:
            for a, b in [(-4.989, -1.327), (0.003, 3.637)]:
                side(m, s, a, b, axles)
            opening(m, 4.302, True)
            opening(m, -0.662, False)
            narrow(m, s, 1.121, 0.807, 1.46, 0.301, 'Transit')
            narrow(m, s, 1.375, 2.673, 1.915, 0.239, 'Route')
        for y in np.linspace(0.443, 0.942, 10):
            m.box('Satin', (-4.267, y, s * 1.275), (1.058, 0.023, 0.012))
        m.box('e4b24c', (-0.379, 2.214, s * 0.412), (8.959, 0.035, 0.035))
        for x in [-3.0, -1.2, 0.31, 2.45, 3.54]:
            m.box('e4b24c', (x, 1.311, s * 0.477), (0.035, 1.912, 0.035))
        # Staggered wheel-arch seats, step-free wheelchair bay behind the middle doors.
        for x in (-4.528, -3.747, -3.06, -2.35, -1.652, 0.37, 1.11, 1.89, 2.79, 3.41):
            h = 1.056 if x < -1.7 or x > 2.5 else 0.707
            m.box(navy, (x, h, s * 0.879), (0.443, 0.099, 0.487), bevel=0.038)
            m.box('375a76', (x - 0.219, h + 0.274, s * 0.879), (0.073, 0.547, 0.48), 0.055, bevel=0.032)
        end(m, s)
    m.box(white, (-2.136, 3.16, 0), (4.49, 0.268, 1.73), bevel=0.117)
    for x in [-3.59, -2.07, -0.59]:
        for z in [-0.412, 0.412]:
            m.oval('Satin', (x, 3.286, z), (0.346, 0.016, 0.346))
    m.box('Cabin', (4.805, 1.18, -0.662), (0.411, 0.211, 0.965))
    chair(m, 4.158, 1.042, -0.712)
    driver(m, 4.191, 1.671, -0.712)
    if m.detail:
        from closeup import transit

        transit(m)
    wheels(m, axles, 0.481, count=10, truck=True)
