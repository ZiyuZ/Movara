"""Front masks, rear lighting signatures and Suzhou service livery."""

from math import cos, pi, sin

import numpy as np
from components import number
from geometry import FONT, LATIN, label, mix
from PIL import Image, ImageDraw, ImageFont


def taxi_signs(m):
    if m.name == 'LavidaTaxi':
        m.texture('TaxiSign', label('苏 州 出 租 汽 车', None, '164570', 65))
        m.texture('RoofLogo', label('苏 州', '133c8b', size=85), emission=0.16)
        m.texture('Vacant', label('空 车', '142b24', '6cffa7', 60), emission=0.48)
        return
    ink = '#203952'
    im = Image.new('RGBA', (704, 180))
    p = ImageDraw.Draw(im)
    p.text((0, 4), 'TAXI', font=ImageFont.truetype(LATIN, 93), fill=ink)
    p.text((255, 5), '曹操新出租', font=ImageFont.truetype(FONT, 84), fill=ink, stroke_width=1)
    p.line((20, 115, 678, 115), fill=ink, width=4)
    p.text(
        (55, 115),
        '苏 州 出 租 汽 车      9 5 1 2 8',
        font=ImageFont.truetype(FONT, 48),
        fill=ink,
        stroke_width=1,
    )
    m.texture('TaxiSign', im)
    im = Image.new('RGBA', (584, 205))
    p = ImageDraw.Draw(im)
    for i in range(3):
        for x in range(580):
            y = round(157 + 11 * i + 14 * sin((x + 58 * i) / 73))
            p.line((x, y, x, y + 8), fill=['#579fb5', '#448297', '#345775'][i])
    for i in range(6):
        h = 132 - 21 * i
        w = 51 - i * 3
        p.rectangle((167 - w * 0.57, h, 167 + w * 0.57, h + 26), fill=ink)
        p.polygon(
            [
                (167 - w * 1.4, h + 3),
                (167 - w, h + 2),
                (167, h - 14),
                (167 + w, h + 2),
                (167 + w * 1.4, h + 3),
                (167, h + 9),
            ],
            fill=ink,
        )
    for k in range(4):
        p.line((297 + k * 21, 158, 297 + k * 21, 72 + k * 15), fill='#405774', width=12)
    for i in range(3):
        x = 393 + 56 * i
        p.polygon(
            [(x, 157), (x + 14, 123), (x + 30, 116), (x + 38, 109), (x + 48, 148), (x + 68, 162)],
            fill='#33617a',
        )
    m.texture('Skyline', im)
    m.texture('RoofLogo', label('曹操新出租', '20588f', size=72))
    m.texture('Available', label('空 车', '192b30', '55f291', 65), emission=0.55)


def roof_box(m):
    h = m.h + 0.022
    if m.name == 'LavidaTaxi':
        for z in (-0.195, 0.195):
            m.box('Gasket', (-0.107, h, z), (0.233, 0.063, 0.072))
        m.box('183474', (-0.107, h + 0.128, 0), (0.257, 0.222, 0.58), bevel=0.03)
        for s in [-1, 1]:
            m.grid(
                [
                    [(-0.107 + 0.132 * s, y, -s * z) for z in (-0.277, 0.277)]
                    for y in (h + 0.224, h + 0.037)
                ],
                'RoofLogo',
                (s, 0, 0),
            )
        m.box('Gasket', (0.766, 0.974, 0.38), (0.075, 0.108, 0.218), bevel=0.01)
        m.grid(
            [[(0.806, y, z) for z in (0.48, 0.28)] for y in (1.019, 0.93)],
            'Vacant',
            (1, 0, 0),
        )
        return
    for x in (-0.224, 0.017):
        m.box('Gasket', (x, h, 0), (0.045, 0.087, 0.474))
    m.box('dbe1e5', (-0.094, h + 0.135, 0), (0.333, 0.183, 0.622), bevel=0.039)
    for s in [-1, 1]:
        for a, b, mat in [(-0.3, -0.061, 'Available'), (-0.048, 0.3, 'RoofLogo')]:
            m.grid(
                [[(-0.094 + 0.17 * s, y, -s * z) for z in (a, b)] for y in (h + 0.212, h + 0.069)],
                mat,
                (s, 0, 0),
            )


class Face:
    def __init__(self, m, s):
        self.m = m
        self.s = s
        self.x = m.nose if s > 0 else m.tail
        self.span = m.l - abs(self.x)

    def point(self, r, t, bias=0.0):
        x, y, w = self.m.skin(self.x, t, 1)
        return (
            x + self.s * ((1 - abs(r) ** 4) * self.span * (1 - 0.12 * (2 * t - 1) ** 2) + bias),
            y + 0.045 * t**5 * (1 - r * r),
            w * r,
        )

    def strip(self, mat, r0, r1, a, b, *, offset=0.009, lens=None, shape=0.0, count=9, shift=0.0):
        if self.m.detail:
            count = max(count, round(32 * abs(r1-r0)))
        def along(k, v):
            r = mix(r0, r1, k)
            base = mix(a[0], b[0], k)
            y = mix(base, mix(a[1], b[1], k), v) + shape * sin(k * pi)
            return self.point(r + (v - 0.5) * shift, y, offset)

        height = max(abs(a[1] - a[0]), abs(b[1] - b[0]))
        rows = [
            [along(k, v) for k in np.linspace(0, 1, count)]
            for v in np.linspace(1, 0, max(3, round(21 * height)))
        ]
        if lens:
            self.m.lens(lens, mat, rows, (self.s, 0, 0))
        else:
            self.m.grid(rows, mat, (self.s, 0, 0))

    def band(self, mat, left, right, t, h, offset=0.01, lens=None, shift=0.0):
        self.strip(mat, left, right, (t, t + h), (t, t + h), offset=offset, lens=lens, shift=shift)

    def panel(self, mat, top, bottom, lo, hi, extra=0.01):
        self.m.grid(
            [
                [self.point(k, mix(hi, lo, t), extra) for k in np.linspace(-w, w, 23)]
                for t in np.linspace(0, 1, 17)
                for w in [mix(top, bottom, t)]
            ],
            mat,
            (self.s, 0, 0),
        )

    def build(self):
        m = self.m
        m.grid(
            [
                [self.point(r, t) for r in np.linspace(-1, 1, 61 if m.detail else 29)]
                for t in [
                    0,
                    0.07,
                    0.125,
                    0.22,
                    0.28,
                    0.43,
                    0.52,
                    0.62,
                    0.69,
                    0.75,
                    0.82,
                    0.89,
                    0.93,
                    0.965,
                    1,
                ]
            ],
            m.body,
            (self.s, 0, 0),
        )
        # Continue the bonnet or boot lid over the radius of the end cap.
        m.grid(
            [
                [
                    ((1 - t) * self.x + t * x, y, z)
                    for x, y, z in [self.point(r, 1) for r in np.linspace(-1, 1, 29)]
                ]
                for t in [0, 1]
            ],
            m.body,
            (0, 1, 0),
        )
        self.band('Gasket', -0.996, 0.996, 0.005, 0.061)
        self.band('Satin', -0.91, 0.91, 0.068, 0.019)
        if self.s == 1:
            self.front()
        else:
            self.rear()

    def front(self):
        m = self.m
        name = m.name
        if name == 'LavidaTaxi':
            self.lavida()
            return
        muscle = name == 'Su7'
        open_grille = name in ('Passat', 'Gl8')
        y = name == 'ModelY'
        high = name in ('Gl8', 'D1', 'Xingyuan')
        self.panel(
            'Gasket',
            0.53 if not open_grille else 0.71,
            0.71 if not open_grille else 0.54,
            0.11,
            0.39 if not open_grille else 0.834,
        )
        if open_grille:
            for v in np.linspace(0.16, 0.798, 12 if m.van else 9):
                width = 0.52 + 0.166 * v
                self.band('Satin' if m.van else 'Alloy', -width, width, v, 0.017, 0.018)
            for k in range(-9, 10):
                self.band('PCB', k * 0.055 - 0.006, k * 0.055 + 0.006, 0.132, 0.662, 0.019)
            self.band('Chrome', -0.72, 0.72, 0.827, 0.042, 0.017)
            if m.van:
                self.band('Alloy', -0.849, 0.849, 0.397, 0.02, 0.021)
        else:
            for j in range(3):
                w = 0.648 - 0.035 * j
                self.band('PCB', -w, w, 0.141 + 0.06 * j, 0.023, 0.017)
        style = {
            'CaoCao60': (0.441, 0.998, 0.611, 0.805, 0.651, 0.918, -0.041),
            'D1': (0.48, 0.989, 0.57, 0.759, 0.666, 0.899, -0.033),
            'Model3': (0.524, 0.976, 0.57, 0.724, 0.767, 0.928, -0.038),
            'QinPlusEV': (0.46, 0.974, 0.592, 0.776, 0.705, 0.866, -0.027),
            'ModelY': (0.619, 0.948, 0.474, 0.623, 0.485, 0.682, -0.015),
            'Passat': (0.581, 0.984, 0.656, 0.829, 0.652, 0.889, -0.03),
            'Gl8': (0.623, 0.986, 0.704, 0.858, 0.762, 0.896, 0.018),
            'Su7': (0.543, 0.922, 0.534, 0.798, 0.573, 0.927, -0.046),
            'Xingyuan': (0.59, 0.963, 0.48, 0.669, 0.63, 0.88, -0.064),
        }[name]
        if y:
            self.band('Gasket', -0.973, 0.973, 0.821, 0.119, 0.013)
            self.band('DRL', -0.951, 0.951, 0.867, 0.039, 0.021)
        if name == 'QinPlusEV':
            self.panel('Alloy', 0.727, 0.476, 0.68, 0.832, 0.012)
            self.band('Chrome', -0.681, 0.681, 0.816, 0.027, 0.023)
        if name == 'D1':
            self.band('Gasket', -0.768, 0.768, 0.678, 0.096, 0.024)
        r1, r2, a, b, c, d, curve = style
        for s in (-1, 1):

            def part(mat, lo, hi, t0, t1, t2, t3, z, channel=None, shift=0.0, *, s=s):
                self.strip(
                    mat,
                    s * lo,
                    s * hi,
                    (t0, t1),
                    (t2, t3),
                    offset=z,
                    lens=channel,
                    shape=curve * min(1.0, ((hi - lo) / 0.26) ** 2),
                    shift=shift * s,
                )

            part('Gasket', r1, r2, a, b, c, d, 0.031, shift=0.047)
            part('Satin', r1 + 0.045, r2 - 0.045, a + 0.013, b - 0.024, c + 0.028, d - 0.026, 0.036)
            inner = r1 + 0.072
            outer = r2 - 0.113
            for k in range(3):
                t = k / 3
                ra = mix(inner, outer, t)
                rb = mix(inner, outer, t + 0.26)
                va = mix((a + b) / 2, (c + d) / 2, t) + curve * 0.5
                vb = mix((a + b) / 2, (c + d) / 2, t + 0.26) + curve * 0.5
                part('Lens', ra, rb, va - 0.04, va + 0.036, vb - 0.04, vb + 0.036, 0.047, 'LowBeam')
            if muscle:
                part('DRL', 0.52, 0.901, 0.784, 0.813, 0.898, 0.925, 0.053)
                part('DRL', 0.574, 0.723, 0.581, 0.613, 0.719, 0.742, 0.053)
                part('DRL', 0.724, 0.905, 0.712, 0.74, 0.627, 0.658, 0.053)
            elif not y:
                part('DRL', r1 + 0.005, r2 - 0.014, b - 0.034, b - 0.009, d - 0.036, d - 0.013, 0.051)
            lamp = 'LeftSignal' if s < 0 else 'RightSignal'
            part('Lens', r2 - 0.108, r2 - 0.021, d - 0.138, d - 0.101, d - 0.116, d - 0.075, 0.047, lamp)
            if not y and not high:
                part('Gasket', 0.78, 0.905, 0.112, 0.231, 0.127, 0.411, 0.023, shift=0.057)
                part('Satin', 0.814, 0.89, 0.14, 0.166, 0.202, 0.236, 0.026)
            if name == 'Xingyuan':
                part('Chrome', 0.38, 0.692, 0.14, 0.167, 0.149, 0.179, 0.025)
            x = m.nose

            def extension(t, u, *, x=x, s=s):
                station = x - u * (0.19 if not high else 0.13)
                return m.skin(station, mix(d - 0.118 * (1 - u), d + 0.068 * u, t), s, 0.003)

            m.grid(
                [[extension(t, u) for u in [0.01, 0.4, 0.7, 1.0]] for t in [0, 0.85]], 'Satin', (0, 0, s)
            )
        badge = 0.817 if not open_grille else 0.712
        if name == 'QinPlusEV':
            badge = 0.785
        if name in ('Model3', 'ModelY', 'Su7'):
            badge = 0.842 if not y else 0.665
        pt = self.point(0, badge, 0.028)
        if name == 'CaoCao60':
            self.strip('Nameplate', 0.267, -0.267, (0.856, 0.928), (0.856, 0.928), offset=0.017)
        elif name == 'Passat':
            m.oval('Alloy', pt, (0.04, 0.087, 0.087))
            m.oval('PCB', (pt[0] + 0.017, pt[1], 0), (0.033, 0.071, 0.071))
            self.sign('VW', badge, 0.138, 0.102, 0.078)
        elif name in ('Model3', 'ModelY'):
            self.band('Satin', -0.047, 0.047, badge, 0.018, 0.037)
            self.panel('Satin', 0.013, 0.004, badge - 0.068, badge, 0.04)
        else:
            self.sign(
                {'Su7': 'mi', 'QinPlusEV': '秦', 'Xingyuan': 'GEELY', 'D1': 'BYD', 'Gl8': 'III'}[name],
                badge,
                0.137,
                0.061,
                0.047,
            )
        x, y0, _ = self.point(0, 0.428 if not high else 0.44, 0.034)
        number(m, x, y0, True)

    def lavida(self):
        """Wide lower intake, chrome grille and two reflector bowls per side."""
        m = self.m
        self.panel('Gasket', 0.91, 0.964, 0.116, 0.371, 0.014)
        for v in (0.158, 0.221, 0.284, 0.347):
            self.band('PCB', -0.904, 0.904, v, 0.014, 0.023)
        self.band('Chrome', -0.936, 0.936, 0.128, 0.013, 0.026)
        self.panel('Gasket', 0.592, 0.486, 0.582, 0.855, 0.012)
        for v in (0.604, 0.674, 0.747, 0.827):
            w = 0.486 + 0.39 * (v - 0.582)
            self.band('Satin', -w, w, v, 0.018, 0.021)
            self.band('Chrome', -w, w, v, 0.006, 0.025)

        # The reflector rings, bulbs and live light surfaces all follow
        # the curvature of the fascia instead of a flat vertical plane.
        samples = np.linspace(0, 2 * pi, 25 if m.detail else 13)

        def ring(r, t, width, height, radii, mat, lens=None):
            grid = [
                [self.point(r + w * width * cos(a), t + w * height * sin(a), x) for a in samples]
                for w, x in radii
            ]
            if lens:
                m.lens(lens, mat, grid, (1, 0, 0))
            else:
                m.grid(grid, mat, (1, 0, 0))

        for side in (-1, 1):
            # Wrap the housing and lens in a single surface around the
            # fender. A flat rectangular decal would cut across the seam.
            for mat, lo, hi, bias in [
                ('Gasket', 0.0, 1.0, 0.018),
                ('Alloy', 0.062, 0.94, 0.023),
            ]:
                lens = []
                for v in np.linspace(lo, hi, 8):
                    row = []
                    for u in np.linspace(0, 1, 23 if m.detail else 13):
                        t = mix(0.585 + v * 0.27, 0.656 + v * 0.262, u)
                        t -= 0.016 * sin(u * pi)
                        r = mix(0.486 + 0.104 * v + lo * 0.23, 1, u)
                        row.append(self.point(side * r, t, bias))
                    for u in (0, 0.18, 0.46, 0.81, 1):
                        t = mix(0.656 + v * 0.262, 0.878 + 0.014 * v, u)
                        row.append(m.skin(m.nose - u * (0.149 - lo * 0.26), t, side, bias - 0.014))
                    lens.append(row)
                m.grid(lens, mat, (1, 0, side))
            for r, t, w, h in [
                (0.663, 0.704, 0.092, 0.095),
                (0.836, 0.738, 0.086, 0.108),
            ]:
                ring(
                    side * r,
                    t,
                    w,
                    h,
                    [(1, 0.026), (0.89, 0.033), (0.02, 0.027)],
                    'Satin',
                )
                ring(side * r, t, w, h, [(0.86, 0.035), (0.57, 0.039)], 'Chrome')
                ring(side * r, t, w, h, [(0.565, 0.038), (0.45, 0.045), (0.28, 0.049), (0, 0.05)], 'Lens', 'LowBeam')
            self.strip(
                'DRL',
                0.59 * side,
                0.953 * side,
                (0.815, 0.834),
                (0.867, 0.889),
                shape=-0.017,
                offset=0.032,
            )
            self.strip(
                'Lens',
                0.9 * side,
                0.966 * side,
                (0.69, 0.744),
                (0.715, 0.777),
                lens='LeftSignal' if side < 0 else 'RightSignal',
                offset=0.038,
            )
            self.strip(
                'Satin',
                0.659 * side,
                0.682 * side,
                (0.128, 0.355),
                (0.128, 0.355),
                offset=0.027,
            )
            ring(
                side * 0.815,
                0.24,
                0.074,
                0.065,
                [(1, 0.031), (0.878, 0.038), (0, 0.037)],
                'Alloy',
            )
            ring(side * 0.815, 0.24, 0.074, 0.065, [(0.82, 0.038), (0, 0.043)], 'Lens')
        self.roundel(0.721, 0.079)
        x, y, _ = self.point(0, 0.472, 0.038)
        number(m, x, y, True)

    def roundel(self, t, r):
        m = self.m
        x, y, _ = self.point(0, t, 0.042)
        m.oval('Alloy', (x, y, 0), (0.026, r, r), 24)
        m.oval('PCB', (x + self.s * 0.009, y, 0), (0.022, 0.89 * r, 0.89 * r), 24)
        for pts in [
            [(-0.404, 0.805), (0, 0.088), (0.404, 0.805)],
            [
                (-0.84, 0.313),
                (-0.392, -0.799),
                (0, -0.076),
                (0.392, -0.799),
                (0.84, 0.313),
            ],
        ]:
            m.pipe(
                'Chrome',
                [(x + self.s * 0.032, y + r * v, r * u) for u, v in pts],
                0.074 * r,
            )

    def sign(self, word, v, w, h, extra):
        m = self.m
        mat = 'Badge' + word
        if mat not in m.images:
            m.texture(mat, label(word, '17232b', 'eeeeeb', 65, word != '秦'))
        x, y, _ = self.point(0, v, extra)
        m.grid(
            [[(x, y + i * h / 2, -self.s * k * w / 2) for k in (-1, 1)] for i in (1, -1)],
            mat,
            (self.s, 0, 0),
        )

    def rear(self):
        m = self.m
        united = m.name in ('QinPlusEV', 'Su7', 'ModelY', 'Passat', 'D1')
        role3 = m.name == 'Model3'
        high = m.name in ('Gl8', 'Xingyuan')
        if united:
            self.band('Gasket', -0.971, 0.971, 0.704, 0.166, 0.013)
            self.band('RedLens', -0.865, 0.865, 0.782, 0.039, 0.024, 'Tail')
            if m.name == 'Su7':
                self.band('RedLens', -0.9, 0.9, 0.851, 0.026, 0.023)
        for s in (-1, 1):

            def part(mat, left, right, a, b, off=0.024, channel=None, shape=0.0, *, s=s):
                self.strip(mat, s * left, s * right, a, b, offset=off, lens=channel, shape=shape)

            inner = 0.49 if not high else 0.598
            part('Gasket', inner - 0.062, 0.978, (0.668, 0.831), (0.621, 0.909), 0.03)
            part('RedLens', inner, 0.955, (0.706, 0.81), (0.672, 0.891), 0.037)
            part(
                'RedLens',
                inner + 0.033,
                0.942,
                (0.778, 0.827),
                (0.815, 0.914),
                0.046,
                'Brake',
                -0.028 if not high else 0.02,
            )
            if not united:
                part('RedLens', inner, 0.95, (0.714, 0.753), (0.745, 0.774), 0.051, 'Tail', -0.022)
            if role3 or high:
                part('RedLens', 0.886, 0.957, (0.593, 0.89), (0.587, 0.89), 0.055, 'Brake')
                part('RedLens', 0.642, 0.953, (0.621, 0.649), (0.581, 0.62), 0.055, 'Brake')
            part('Lens', inner + 0.027, inner + 0.141, (0.668, 0.701), (0.667, 0.699), 0.052, 'Reverse')
            part(
                'Lens',
                inner + 0.187,
                0.903,
                (0.672, 0.708),
                (0.691, 0.737),
                0.054,
                'LeftSignal' if s < 0 else 'RightSignal',
            )
            part('RedLens', 0.702, 0.913, (0.179, 0.213), (0.198, 0.247), 0.02)
            x = m.tail
            m.grid(
                [
                    [
                        m.skin(x + u * 0.27, mix(0.651 + 0.138 * u, 0.876 - 0.045 * u, t), s, 0.004)
                        for u in [0.0, 0.36, 0.66, 1.0]
                    ]
                    for t in [0, 0.5, 1.0]
                ],
                'RedLens',
                (0, 0, s),
            )
            m.lens(
                'Brake',
                'RedLens',
                [
                    [
                        m.skin(x + u * 0.267, 0.788 + 0.031 * u + 0.034 * t, s, 0.013)
                        for u in [0.0, 0.36, 0.66, 1.0]
                    ]
                    for t in [0, 1.0]
                ],
                (0, 0, s),
            )
            if m.name in ('Gl8', 'Passat'):
                part('Satin', 0.514, 0.876, (0.045, 0.098), (0.042, 0.112))
        self.band('Satin', -0.93, 0.93, 0.099, 0.067)
        if m.name == 'Su7':
            for k in range(-4, 5):
                self.band('Gasket', k * 0.09 - 0.007, k * 0.09 + 0.007, 0.02, 0.173, 0.02)
        if m.name == 'LavidaTaxi':
            self.roundel(0.734, 0.065)
            self.band('Nameplate', 0.348, 0.59, 0.567, 0.043, 0.021)
        else:
            self.band('Nameplate', -0.275, 0.275, 0.594, 0.068, 0.027)
        if m.name in ('Gl8', 'QinPlusEV', 'Passat', 'D1'):
            self.band('Alloy', -0.739, 0.739, 0.556, 0.021, 0.025)
        x, y, _ = self.point(0, 0.393, 0.024)
        number(m, x, y, False)


def ends(m):
    for s in (-1, 1):
        Face(m, s).build()
    # Thin pressed shut line under each deck lid.
    for s, x in [(1, m.nose), (-1, m.tail)]:
        m.pipe(
            'Gasket',
            [
                (x, m.shoulder(x) + 0.045 * (1 - r * r), r * (m.width(x) - 0.046))
                for r in np.linspace(-0.89, 0.89, 18)
            ],
            0.004,
        )


def roof_ad(m, name):
    m.texture('Route', label(name, '1c252d', 'ffaf38', 64), emission=0.75)
