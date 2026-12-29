"""Wheel, interior and identifier fittings shared by the local vehicle set."""

from math import cos, pi, sin

from geometry import FONT, LATIN, angular
from PIL import Image, ImageDraw, ImageFont
from registration import registrations


def plate(m, registration):
    """Illustrative plate numbers. Rendering selects a row per instance."""
    green = len(registration) == 8
    bus = m.name == 'HigerA10'
    w, h = 384, 120
    out = Image.new('RGB', (w, 8 * h))
    for row, code in enumerate(registrations(m.name, registration)):
        im = Image.new('RGB', (w, h), '#0d49a6')
        pen = ImageDraw.Draw(im)
        if green:
            for y in range(h):
                t = y / (h - 1)
                color = (int(237 - 131 * t), int(250 - 26 * t), int(241 - 103 * t))
                pen.line((0, y, w, y), color, width=1)
            if bus:
                pen.rectangle((0, 0, w * 0.49, h), fill='#f5bf23')
        fg = '#17291b' if green else 'white'
        pen.rounded_rectangle((4, 4, w - 5, h - 5), 7, outline=fg, width=3)
        for i, c in enumerate(code):
            font = ImageFont.truetype(FONT if i == 0 else LATIN, 74)
            glyph = Image.new('L', (100, 100))
            ImageDraw.Draw(glyph).text((50, 47), c, anchor='mm', font=font, fill=255, stroke_width=1)
            width = 41 if not green else 36
            trim = glyph.crop(glyph.getbbox()).resize((width if i else width + 6, 74))
            x = 14 + round(i * (w - 36) / (len(code))) + (10 if i > 1 else 0)
            im.paste(fg, (x, 22, x + trim.width, 96), trim)
            if i == 1:
                pen.ellipse((x + width + 2, 54, x + width + 12, 64), fill=fg)
        out.paste(im, (0, row * h))
    m.texture('Plate', out)
    m.materials['Plate']['extras'] = {'movaraRows': 8}


def number(m, x, y, front):
    w = 0.48 if m.name not in ('Passat', 'Gl8', 'LavidaTaxi') else 0.44
    s = 1 if front else -1
    m.box('Gasket', (x - s * 0.006, y, 0), (0.02, 0.153, w + 0.02))
    m.grid(
        [[(x + s * 0.006, y + v, -s * a * w * 0.5) for a in (-1, 1)] for v in (0.069, -0.069)],
        'Plate',
        (s, 0, 0),
        tex=[(0, 0), (1, 0), (0, 0.125), (1, 0.125)],
    )


def wheels(m, axles, radius, count=7, rotor='Satin', truck=False):
    """A glTF wheel pivot is the unscaled wheel centre, not its outer rim."""
    _, width, _, _ = m.size
    section = 0.27 if truck else 0.226
    track = width * 0.5 - section * 0.5 - (0.034 if truck else 0.042)
    for side in (-1, 1):
        name = 'Left' if side < 0 else 'Right'
        a = 'Wheel_Front_' + name
        b = 'Wheel_Rear_' + name
        x, y, z = axles[0], radius, side * track
        m.anchor(b, (axles[1], y, z))
        m.aliases[b] = a
        with m.joint(a, (x, y, z)):
            w = section * 0.5
            rim = y * (0.59 if truck else 0.713)
            if m.detail:
                from closeup import wheel

                wheel(m, x, y, z, side, rim, w, count, truck)
                continue
            m.barrel(
                'Tire',
                x,
                y,
                z,
                [
                    (rim, -w * 0.97),
                    (y * 0.88, -w),
                    (y * 0.966, -w * 0.86),
                    (y, -w * 0.71),
                    (y, w * 0.71),
                    (y * 0.966, w * 0.87),
                    (y * 0.88, w),
                    (rim, w * 0.97),
                ],
                32,
            )
            for j in [-0.45, 0.04, 0.49]:
                m.barrel('Gasket', x, y, z, [(y + 0.0009, w * j - 0.005), (y + 0.0009, w * j + 0.005)], 32)
            m.barrel(
                'Gasket',
                x,
                y,
                z,
                [(0.0001, -0.82 * w), (rim, -0.89 * w), (rim, 0.89 * w), (0.0001, 0.89 * w)],
                24,
            )
            m.barrel(
                'Alloy',
                x,
                y,
                z,
                [
                    (rim * 0.94, side * w * 0.91),
                    (rim, side * w),
                    (rim + 0.007, side * w),
                    (rim + 0.011, side * w * 0.94),
                ],
                32,
            )
            m.barrel(rotor, x, y, z, [(rim * 0.25, side * w * 0.9), (rim * 0.81, side * w * 0.9)], 24)
            spokes(m, x, y, z, side, rim, w, count, truck)
            m.barrel(
                'Alloy',
                x,
                y,
                z,
                [
                    (0, side * w * 1.12),
                    (rim * 0.275, side * w * 1.12),
                    (rim * 0.36, side * w * 0.96),
                    (rim * 0.35, side * w * 0.86),
                ],
                20,
            )
            m.barrel('Satin', x, y, z, [(0, side * w * 1.15), (rim * 0.133, side * w * 1.15)], 15)
            for j in range(5):
                q = 2 * pi * j / 5
                m.barrel(
                    'Gasket',
                    x + rim * 0.224 * cos(q),
                    y + rim * 0.224 * sin(q),
                    z,
                    [(0, side * w * 1.138), (0.008, side * w * 1.138)],
                    6,
                )


def spokes(m, x, y, z, side, rim, w, count, truck):
    for k in range(count):
        angle = (k + 0.5) * 2 * pi / count

        def knot(r, t, h, angle=angle):
            q = angle + side * t * pi / count
            return (x + rim * r * cos(q), y + rim * r * sin(q), z + w * side * h)

        if truck:
            m.oval('Gasket', knot(0.72, 0, 1.02), (0.027, 0.027, 0.011), 8)
        else:
            m.grid(
                [
                    [knot(0.17, -0.53, 0.93), knot(0.17, 0.36, 0.94)],
                    [knot(0.58, -0.45, 1.02), knot(0.61, 0.28, 0.98)],
                    [knot(0.96, -0.33, 1), knot(0.96, 0.62, 1)],
                ],
                'Alloy',
                (0, 0, side),
            )
            m.panel(
                'Satin',
                knot(0.37, -0.27, 1.034),
                knot(0.94, -0.19, 1.045),
                knot(0.94, 0.1, 1.045),
                knot(0.64, -0.01, 1.033),
            )


def chair(m, x, y, z, rich=True):
    """Seat reference is the centre of the cushion."""
    m.box('Cabin', (x, y, z), (0.47, 0.112, 0.44), bevel=0.044)
    m.box('Cabin', (x - 0.245, y + 0.308, z), (0.128, 0.605, 0.443), 0.13, bevel=0.062)
    if rich:
        for s in (-1, 1):
            m.box('30343b', (x - 0.176, y + 0.311, z + 0.184 * s), (0.124, 0.53, 0.083), 0.13, bevel=0.044)
            m.box('Alloy', (x - 0.283, y + 0.616, z + 0.061 * s), (0.013, 0.135, 0.013))
    m.box('Cabin', (x - 0.297, y + 0.707, z), (0.147, 0.196, 0.275), 0.1, bevel=0.062)


def driver(m, x, y, z):
    m.anchor('DriverSeat', (x, y, z), steeringWheel=True)
    m.box('Cabin', (x + 0.477, y - 0.32, z), (0.26, 0.092, 0.116), -0.25)
    ring = [
        (x + 0.355 + 0.039 * cos(a), y - 0.294 + 0.153 * cos(a), z + 0.16 * sin(a)) for a in angular(20)
    ]
    m.pipe('Gasket', ring, 0.017)
    m.box('Gasket', (x + 0.36, y - 0.304, z), (0.05, 0.085, 0.13))
    m.box('Satin', (x + 0.36, y - 0.307, z), (0.029, 0.036, 0.296))
    m.box('Satin', (x + 0.35, y - 0.383, z), (0.033, 0.125, 0.03), -0.25)


def interior(m, xf, xr, seat_y, seat_x, rider_x, seat_z, dash_y, van=False):
    w = m.size[1]
    m.box('Cabin', ((xf + xr) / 2, 0.208, 0), (xf - xr, 0.113, w - 0.20))
    m.box('20252b', (xf - 0.14, dash_y - 0.112, 0), (0.443, 0.209, w - 0.25), bevel=0.04)
    m.box('353b41', (xf - 0.265, dash_y - 0.058, 0), (0.16, 0.103, w - 0.26), bevel=0.02)
    m.box('Gasket', (xf - 0.33, dash_y + 0.017, 0), (0.036, 0.188, 0.323), -0.18)
    m.box('DarkGlass', (xf - 0.352, dash_y + 0.017, 0), (0.007, 0.171, 0.302), -0.18)
    m.box('Cabin', (seat_x + 0.25, 0.39, 0), (0.73, 0.3, 0.22), bevel=0.05)
    for z in (-seat_z, seat_z):
        chair(m, seat_x, seat_y, z)
        chair(m, rider_x, seat_y + 0.01, z, False)
    if van:
        for z in (-seat_z, seat_z):
            chair(m, rider_x - 0.74, seat_y + 0.045, z, False)
    else:
        m.box('Cabin', (rider_x, seat_y, 0), (0.457, 0.115, w * 0.25))
        m.box('Cabin', (rider_x - 0.237, seat_y + 0.296, 0), (0.135, 0.604, w * 0.27), 0.127)
        m.box('Cabin', (rider_x - 0.294, seat_y + 0.64, 0), (0.115, 0.123, 0.21))
    driver(m, seat_x, seat_y + 0.632, -seat_z)
