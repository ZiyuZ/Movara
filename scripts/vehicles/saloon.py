"""Original lofted passenger bodies. Panels are split around moving doors."""

from math import cos, pi, sin, sqrt

import numpy as np
from components import interior, plate, wheels
from dimensions import MODELS
from geometry import Model, label, mix
from profiles import P


def span(a, b, n):
    return np.linspace(a, b, n + 1)


class Shell(Model):
    def __init__(self, name, *, detail=False):
        super().__init__(name, MODELS[name], detail=detail)
        self.p = p = P[name]
        self.l = self.size[0] * 0.5
        self.w = self.size[1] * 0.5
        self.h = self.size[2]
        self.axles = (self.l - p.nose, self.l - p.nose - self.size[3])
        self.van = name == 'Gl8'
        self.sliding = name in ('Gl8', 'D1')
        self.fast = name in ('Model3', 'Su7', 'ModelY')
        self.high = self.sliding or name in ('ModelY', 'Xingyuan', 'CaoCao60')
        self.frameless = name in ('Su7', 'Model3', 'ModelY')
        self.cut = 0.125 if self.van else 0.155
        self.nose = self.l - self.cut
        self.tail = -self.l + 0.11
        self.sill = 0.186 if self.high else 0.156
        self.arch = p.tire + 0.046
        self.body = 'paint'
        if name == 'CaoCao60':
            self.material('Porcelain', '8bd8e8', 0.22, 0.25)
            self.body = 'Porcelain'
        if name in ('D1', 'LavidaTaxi'):
            self.material('Pearl', 'f1f3f1', 0.25, 0.23)
            self.body = 'Pearl'
        self.texture('Nameplate', label(p.badge, None, 'd0d5d9', 54, True))
        plate(self, p.reg)

    def form(self, points):
        # Round the bumper corners after fitting trim and optical surfaces,
        # keeping the shut lines continuous across the different materials.
        if (self.node or '').startswith('Wheel_'):
            return points
        x, y, z = points[..., 0], points[..., 1], points[..., 2]
        if np.max(np.abs(x)) < self.l - 0.55:
            return points
        front = x > 0
        cap = np.where(front, self.p.bonnet, self.p.boot)
        t = np.clip((np.abs(x) - self.l + 0.53) / 0.53, 0.0, 1.0)
        h = np.clip((y - self.sill) / (cap - self.sill), 0.0, 1.0)
        w = np.clip((np.abs(z) / self.w - 0.54) / 0.46, 0.0, 1.0)
        wrap = (0.225 if self.fast else 0.169 if not self.van else 0.151) * w**2.45
        lips = 0.124 * (1 - h) ** 5 + np.where(front, 0.169 if self.fast else 0.084, 0.094) * h**3
        crease = 0.019 * np.cos((h - 0.316) * pi * 3.8) + 0.004
        x -= np.sign(x) * (wrap * t + (lips - crease) * t * t)
        y += 0.063 * t * t * (1 - h) ** 4 - 0.025 * t * h**3
        z *= 1.0 - 0.12 * t**2 * w**2
        return points

    def width(self, x):
        # Shoulder taper and rounded corners at each end.
        u = (x - self.tail) / (self.nose - self.tail)
        return self.w * (
            1 - 0.056 * max(0, 1 - u * 4) ** 2 - 0.087 * max(0, 4 * u - 3) ** 2 - 0.015 * sin(pi * u) ** 2
        )

    def shoulder(self, x):
        p = self.p
        low = p.belt - 0.064 * x / self.l
        if x > p.screen:
            k = (x - p.screen) / (self.nose - p.screen)
            return mix(self.shoulder(p.screen), p.bonnet, k) + 0.034 * sin(k * pi)
        if x < p.back:
            return mix(self.shoulder(p.back), p.boot, (x - p.back) / (self.tail - p.back))
        return low + 0.037 * (x / self.l) ** 2

    def lip(self, x):
        for q in self.axles:
            d = abs(x - q)
            if d < self.arch - 1e-6:
                return self.p.tire + sqrt(max(0, self.arch**2 - d * d))
            if d < self.arch + 0.027:
                return mix(self.p.tire, self.sill, max(0, (d - self.arch) / 0.027))
        return self.sill

    def skin(self, x, t, s, extra=0.0):
        a = self.lip(x)
        b = self.shoulder(x)
        h = mix(a, b, t)
        f = (h - self.sill) / (b - self.sill)
        w = self.width(x) + np.interp(
            f,
            [0, 0.08, 0.18, 0.38, 0.57, 0.75, 0.89, 0.96, 1],
            [-0.066, -0.045, -0.038, -0.019, -0.012, -0.002, 0, -0.012, -0.046],
        )
        return (x, h, s * (w + extra))

    def side(self, side, lo, hi, door=None):
        if hi <= lo:
            return
        step = 0.062 if self.detail else 0.14
        cuts = list(span(lo, hi, max(2, round((hi - lo) / step))))
        for q in self.axles:
            for x in [q + self.arch * cos(t) for t in span(0, pi, 18)] + [
                q + s * (self.arch + 0.027) for s in [-1, 1]
            ]:
                if lo < x < hi:
                    cuts.append(x)
        cuts = sorted(set(cuts))
        steps = [0, 0.07, 0.125, 0.28, 0.52, 0.69, 0.82, 0.89, 0.965, 1]
        if self.detail:
            steps = sorted(steps + [0.035, 0.09, 0.16, 0.22, 0.4, 0.61, 0.75, 0.86, 0.93, 0.984])
        layers = [[self.skin(x, t, side) for x in cuts] for t in steps]
        self.grid(layers, self.body, (0, 0, side))
        if door:
            # Inner lining and folded metal edges. Leave a genuine opening in the shell.
            inner = [
                [(x, y, z - side * (0.076 if y > self.sill + 0.13 else 0.025)) for x, y, z in row]
                for row in layers
            ]
            self.grid(inner, 'Cabin', (0, 0, -side))
            for layer in (0, -1):
                self.grid([layers[layer], inner[layer]], self.body)
            for i in (0, -1):
                self.grid([[row[i] for row in layers], [row[i] for row in inner]], self.body)
            self.pipe('Gasket', [r[0] for r in layers], 0.0065)
            self.pipe('Gasket', [r[-1] for r in layers], 0.0065)
            self.pipe('Gasket', layers[0], 0.007)
            x = lo + 0.161
            z = self.width(x)
            y = self.shoulder(x) - 0.108
            if self.detail:
                from closeup import door_trim

                door_trim(self, side, lo, hi, x, y, z)
            self.box('Gasket', (x, y, (z - 0.004) * side), (0.182, 0.041, 0.013), bevel=0.006)
            self.box(
                'Alloy' if not self.frameless else 'Satin',
                (x, y, (z + 0.006) * side),
                (0.157, 0.026, 0.021),
                bevel=0.012,
            )
            self.box(
                '34353b',
                ((lo + hi) / 2, y - 0.136, (self.width((lo + hi) / 2) - 0.118) * side),
                ((hi - lo) * 0.61, 0.053, 0.096),
                bevel=0.024,
            )
            self.box(
                'Satin',
                ((lo + hi) / 2, y - 0.03, (self.width((lo + hi) / 2) - 0.107) * side),
                ((hi - lo) * 0.24, 0.031, 0.041),
                bevel=0.011,
            )

    def roof_height(self, x):
        p = self.p
        u = (x - p.rear) / (p.crown - p.rear)
        return self.h - 0.045 - (0.042 if self.van else 0.108 if self.fast else 0.084) * (2 * u - 1) ** 2

    def roof_width(self, x):
        p = self.p
        u = (x - p.rear) / (p.crown - p.rear)
        return self.w * ((0.876 if self.van else 0.801) - (0.034 if self.van else 0.06) * (2 * u - 1) ** 2)

    def cabin(self, x, z, k, s, out=0.0):
        """From a point on the shoulder to one on the edge of the roof."""
        body = mix(x, z, k)
        relief = (0.037 if self.van else 0.057 if self.fast else 0.046) * sin(k * pi)
        return (
            body,
            mix(self.shoulder(x), self.roof_height(z), k) + relief * (0.32 + 0.68 * min(1.0, abs(body))),
            s * (mix(self.width(x) - 0.046, self.roof_width(z), k) + 0.022 * sin(k * pi) + out),
        )

    def pane(self, s, xb, xe, xtb, xte, fixed=False):
        def point(a, b, lift=0.0):
            return self.cabin(mix(xb, xe, a), mix(xtb, xte, a), b, s, lift)

        def frame(u, v, r, t, mat, lift=0.0):
            self.grid([[point(x, y, lift) for x in span(u, v, 4)] for y in span(r, t, 4)], mat, (0, 0, s))

        if xe - xb < 0.12 or xte - xtb < 0.08:
            frame(0, 1, 0, 1, self.body)
            return
        a = 0.066 / (xe - xb)
        if fixed:
            # The rear quarter can have a small fixed light or a broad
            # painted pillar. Follow the same surface as the adjoining door.
            frame(0, 0.33 if self.van else 0.58, 0, 1, self.body)
            a = 0.33 if self.van else 0.58
            b = 0.948
        else:
            b = 1 - a
        frame(0 if not fixed else a, 1, 0, 0.065, 'Gasket')
        frame(0 if not fixed else a, 1, 0.904, 1, self.body if not self.frameless else 'Gasket')
        if not fixed:
            frame(0, a, 0.065, 0.904, 'Gasket')
        frame(b, 1, 0.065, 0.904, 'Gasket')
        frame(a, b, 0.065, 0.904, 'MI_Glass')
        if self.name not in ('D1', 'Model3', 'ModelY', 'Xingyuan'):
            self.pipe('Alloy', [point(x, 0.038, 0.005) for x in span(0, 1, 6)], 0.009)
        if not self.frameless:
            self.pipe('Gasket', [point(x, 0.904, 0.006) for x in span(0, 1, 6)], 0.012)

    def glass(self):
        p = self.p
        for sign, base, top in [(1, p.screen, p.crown), (-1, p.back, p.rear)]:

            def surf(t, r, *, base=base, top=top, sign=sign):
                x, y, w = self.cabin(base, top, t, 1)
                return x + sign * 0.046 * (1 - r * r) * sin(pi * t), y + 0.045 * (1 - r * r), r * w

            def piece(r1, r2, a, b, mat, *, sign=sign, surf=surf):
                self.grid(
                    [[surf(t, r) for r in span(r1, r2, 12)] for t in span(a, b, 7)], mat, (sign, 1, 0)
                )

            w = 0.92 if sign == 1 else 0.84
            piece(-w, w, 0.085, 0.93, 'MI_Glass')
            piece(-1, -w, 0, 1, self.body)
            piece(w, 1, 0, 1, self.body)
            piece(-w, w, 0, 0.085, 'Gasket')
            piece(-w, w, 0.93, 1, 'Gasket')
            if self.detail:
                from closeup import glazing

                glazing(self, sign, surf, w)
            if sign == 1:
                if not self.detail:
                    for r in [-0.79, 0.04]:
                        self.beam('Gasket', surf(0.083, r), surf(0.095, r + 0.58), 0.017)
                self.box('Gasket', (top - 0.052, self.h - 0.198, 0), (0.069, 0.057, 0.236), bevel=0.025)
            if sign < 0:
                self.lens(
                    'Stop',
                    'RedLens',
                    [[surf(t, r) for r in span(-0.23, 0.23, 6)] for t in (0.942, 0.984)],
                    (-1, 0, 0),
                )

        def point(x, r):
            return (x, self.roof_height(x) + 0.045 * (1 - r * r), r * self.roof_width(x))

        self.grid(
            [[point(x, r) for r in span(-1, 1, 12)] for x in span(p.rear, p.crown, 18)],
            'DarkGlass' if self.frameless or self.name == 'Xingyuan' else self.body,
            (0, 1, 0),
        )
        for s in [-1, 1]:
            arc = [point(x, s) for x in span(p.rear, p.crown, 17)]
            self.pipe(self.body, arc, 0.017)
            if self.van:
                self.pipe('Alloy', [(x, y + 0.044, z * 0.94) for x, y, z in arc], 0.022)
        if self.name not in ('D1', 'CaoCao60'):
            self.box(
                self.body,
                (p.rear + 0.24, self.roof_height(p.rear + 0.24) + 0.057, 0),
                (0.156, 0.058, 0.048),
                -0.23,
                bevel=0.019,
            )
        for front, a, b in [(1, p.screen, self.nose), (-1, p.back, self.tail)]:
            if self.detail:
                from closeup import bonnet

                bonnet(self, front, a, b)
                continue
            self.grid(
                [
                    [
                        (x, self.shoulder(x) + 0.045 * (1 - r * r), r * (self.width(x) - 0.046))
                        for r in span(-1, 1, 16)
                    ]
                    for x in span(a, b, 10)
                ],
                self.body,
                (0, 1, 0),
            )
            for s in [-1, 1]:

                def edge(x, *, a=a, b=b, s=s):
                    t = (x - a) / (b - a)
                    r = (0.89 - 0.12 * t) * s
                    return x, self.shoulder(x) + 0.045 * (1 - r * r), r * (self.width(x) - 0.046)

                if abs(b - a) > 0.18:
                    self.pipe('Satin', [edge(x) for x in span(a, b, 9)], 0.0037)

    def make_side(self, s):
        p = self.p
        left = 'Left' if s < 0 else 'Right'
        self.side(s, self.tail, p.quarter)
        self.side(s, p.front_door, self.nose)
        # Width of the fixed rear quarter window and of the A pillar.
        end = min(p.rear + (0.68 if self.van else 0.23 if self.high else 0.115), p.divider - 0.49)
        bot = p.divider
        top = p.divider - 0.015
        self.pane(s, p.back, p.quarter, p.rear, end, True)
        self.pane(s, p.front_door, p.screen, p.crown - 0.055, p.crown, True)
        for front, lo, hi, tlo, thi in [
            (True, bot, p.front_door, top, p.crown - 0.055),
            (False, p.quarter, bot, end, top),
        ]:
            slot = ('Front' if front else 'Rear') + left
            slide = not front and (self.van or (self.name == 'D1' and s > 0))
            motion = (
                {'slot': slot, 'kind': 'slide', 'offset': [-0.905 * (hi - lo), 0.0, s * 0.172]}
                if slide
                else {'slot': slot, 'kind': 'swing', 'angle': s * (1.08 if front else 1.145)}
            )
            with self.joint('Door_' + slot, (hi, 0.546, s * (self.width(hi) - 0.036)), movaraDoor=motion):
                self.side(s, lo, hi, slot)
                self.pane(s, lo, hi, tlo, thi)
                if front:
                    anchor = hi - 0.135
                    y = self.shoulder(anchor) + 0.088
                    self.beam(
                        'Gasket',
                        (anchor + 0.035, y - 0.049, s * (self.w - 0.10)),
                        (anchor, y, s * (self.w + 0.055)),
                        0.052,
                    )
                    self.oval('Gasket', (anchor, y + 0.031, s * (self.w + 0.082)), (0.082, 0.074, 0.125))
                    self.oval(
                        self.body, (anchor + 0.011, y + 0.056, s * (self.w + 0.087)), (0.083, 0.062, 0.123)
                    )
                    self.oval(
                        'Mirror', (anchor - 0.06, y + 0.04, s * (self.w + 0.092)), (0.023, 0.054, 0.099)
                    )
                    if self.name in ('CaoCao60', 'LavidaTaxi'):
                        self.grid(
                            [
                                [
                                    (x, v, s * (self.width(x) + 0.002))
                                    for x in span(0.012 if s > 0 else 0.779, 0.779 if s > 0 else 0.012, 9)
                                ]
                                for v in (0.757, 0.702, 0.637, 0.560)
                            ],
                            'TaxiSign',
                            (0, 0, s),
                        )
                elif self.name == 'CaoCao60':
                    self.grid(
                        [
                            [
                                (x, v, s * (self.width(x) + 0.002))
                                for x in span(-0.94 if s > 0 else -0.29, -0.29 if s > 0 else -0.94, 9)
                            ]
                            for v in (0.826, 0.763, 0.712, 0.667, 0.604)
                        ],
                        'Skyline',
                        (0, 0, s),
                    )
        self.box(
            'Cabin',
            (-0.09, 0.19, s * (self.w - 0.103)),
            (self.axles[0] - self.axles[1] - 2 * self.arch, 0.133, 0.093),
        )
        self.box(
            self.body,
            ((self.axles[0] + self.axles[1]) / 2, 0.183, s * (self.w - 0.049)),
            (self.axles[0] - self.axles[1] - 2 * self.arch - 0.04, 0.092, 0.062),
        )
        self.beam(
            'Gasket',
            (bot, 0.21, s * (self.w - 0.102)),
            (top, self.h - 0.085, s * (self.roof_width(top) - 0.014)),
            0.076,
            0.078,
        )
        self.pipe(self.body, [self.cabin(p.screen, p.crown, k, s) for k in span(0, 1, 9)], 0.026)
        for q in self.axles:
            rim = []
            for a in span(pi, 0, 18):
                x = q + self.arch * cos(a)
                rim.append((x, p.tire + self.arch * sin(a), s * (self.width(x) - 0.018)))
            self.grid([rim, [(x, y, s * (self.w - 0.32)) for x, y, z in rim]], 'Gasket')
            self.pipe('Satin' if self.high else self.body, rim, 0.013)
            self.grid(
                [
                    [(x, y, s * (self.w - 0.32)) for x, y, z in rim],
                    [(x, 0.17, s * (self.w - 0.32)) for x, y, z in rim],
                ],
                'Gasket',
            )

    def build(self):
        from fascia import ends, roof_box, taxi_signs

        p = self.p
        if self.name in ('CaoCao60', 'LavidaTaxi'):
            taxi_signs(self)
        for s in (-1, 1):
            self.make_side(s)
        self.glass()
        if self.name in ('CaoCao60', 'LavidaTaxi'):
            roof_box(self)
        ends(self)
        if self.detail:
            from closeup import fittings

            fittings(self)
        self.box(
            'Gasket',
            ((self.tail + self.nose) * 0.5, 0.173, 0),
            (self.nose - self.tail, 0.05, self.w * 1.32),
        )
        interior(
            self,
            p.screen,
            p.back,
            self.h - 0.988,
            p.driver,
            p.divider - 0.477,
            self.w * 0.447,
            self.shoulder(p.screen),
            self.van,
        )
        wheels(self, self.axles, p.tire, p.spokes, 'Satin' if self.frameless else 'PCB')
        self.export()
