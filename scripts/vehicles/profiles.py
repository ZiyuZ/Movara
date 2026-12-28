"""Shared side elevations of the drivable and parking assets, in metres."""

from dataclasses import dataclass


@dataclass(frozen=True)
class Profile:
    # Front overhang, rolling radius, belt line at centre, bonnet and boot edge.
    nose: float
    tire: float
    belt: float
    bonnet: float
    boot: float
    # From the centre of the vehicle in metres. Glass overlaps A and C pillars.
    screen: float
    back: float
    crown: float
    rear: float
    divider: float
    quarter: float
    front_door: float
    driver: float
    spokes: int
    reg: str
    badge: str


P = {
    'CaoCao60': Profile(
        0.932,
        0.335,
        0.933,
        0.793,
        0.963,
        1.055,
        -1.85,
        0.231,
        -1.088,
        -0.192,
        -1.31,
        0.984,
        0.211,
        6,
        '苏ED86952',
        'M A P L E',
    ),
    'QinPlusEV': Profile(
        0.985,
        0.321,
        0.925,
        0.770,
        1.01,
        1.102,
        -1.795,
        0.202,
        -0.934,
        -0.212,
        -1.305,
        0.962,
        0.168,
        8,
        '苏UD27085',
        'B Y D',
    ),
    'Model3': Profile(
        0.835,
        0.335,
        0.858,
        0.667,
        0.919,
        1.176,
        -1.928,
        0.327,
        -0.832,
        -0.126,
        -1.288,
        1.054,
        0.224,
        9,
        '苏EF58136',
        'T E S L A',
    ),
    'ModelY': Profile(
        0.907,
        0.361,
        0.954,
        0.751,
        1.061,
        1.322,
        -2.038,
        0.434,
        -1.043,
        -0.141,
        -1.36,
        1.032,
        0.245,
        7,
        '苏UD68750',
        'T E S L A',
    ),
    'Su7': Profile(
        1.012,
        0.350,
        0.873,
        0.69,
        0.931,
        1.171,
        -2.081,
        0.261,
        -0.799,
        -0.178,
        -1.389,
        1.016,
        0.197,
        5,
        '苏EF23951',
        'X I A O M I',
    ),
    'Passat': Profile(
        0.957,
        0.336,
        0.920,
        0.795,
        0.987,
        1.107,
        -1.949,
        0.305,
        -0.987,
        -0.206,
        -1.35,
        0.986,
        0.16,
        10,
        '苏E71962',
        'P A S S A T',
    ),
    'Gl8': Profile(
        1.055,
        0.355,
        1.035,
        0.896,
        1.048,
        1.587,
        -2.349,
        0.688,
        -2.166,
        -0.126,
        -1.295,
        1.098,
        0.37,
        10,
        '苏U86207',
        'B U I C K',
    ),
    'D1': Profile(
        0.795,
        0.325,
        0.955,
        0.796,
        1.005,
        1.335,
        -2.028,
        0.403,
        -1.51,
        -0.145,
        -1.215,
        0.981,
        0.268,
        5,
        '苏UD13297',
        'B Y D',
    ),
    'Xingyuan': Profile(
        0.765,
        0.313,
        0.916,
        0.735,
        0.969,
        1.132,
        -1.853,
        0.264,
        -1.195,
        -0.152,
        -1.121,
        0.812,
        0.143,
        4,
        '苏ED42605',
        'G E E L Y',
    ),
}
