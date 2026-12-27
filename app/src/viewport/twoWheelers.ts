import {
    BoxGeometry,
    BufferGeometry,
    Color,
    CylinderGeometry,
    ExtrudeGeometry,
    Float32BufferAttribute,
    Shape,
    SphereGeometry,
    TorusGeometry,
    Vector3,
} from 'three'
import { mergeGeometries } from 'three/addons/utils/BufferGeometryUtils.js'
import type { EntitySnapshot } from '@/generated'
import type { BikeFit } from './models'

// Dimensions in metres, +X forward. The rider, forks and contact patches
// use the same hard points at every level of detail.
function frame(
    wheelbase: number,
    radius: number,
    seat: number,
    grip: number,
    foot: number,
    lean: number,
) {
    const fit: BikeFit = {
        seat: new Vector3(-0.18, seat, 0),
        hand: new Vector3(0.38, grip, 0.295),
        crank: new Vector3(foot, 0.28, 0),
        left: new Vector3(foot, 0.28, -0.153),
        right: new Vector3(foot, 0.28, 0.153),
        lean,
    }
    return { axle: wheelbase / 2, radius, fit }
}
export const frames = {
    step: frame(1.12, 0.253, 0.76, 1.02, 0.21, -0.2),
    courier: frame(1.18, 0.268, 0.79, 1.04, 0.19, -0.28),
    scooter: frame(1.31, 0.292, 0.79, 1.06, 0.23, -0.22),
    commuter: frame(1.29, 0.307, 0.8, 1.01, 0.04, -0.39),
    roadster: frame(1.406, 0.328, 0.815, 1.01, 0, -0.42),
    sport: frame(1.43, 0.326, 0.836, 0.936, -0.078, -0.69),
}
export type Style = keyof typeof frames

export function poweredStyle(e: EntitySnapshot): Style | undefined {
    const variant = (Math.imul(e.id, 0x9e3779b1) & 0x40000000) !== 0
    if (e.vehicle_body === 'Motorcycle') return variant ? 'sport' : 'roadster'
    if (e.vehicle_body === 'ElectricMotorcycle') return variant ? 'commuter' : 'scooter'
    if (e.rider?.kind === 'DeliveryBike') return 'courier'
    if (e.rider?.kind === 'ElectricBike') return variant ? 'step' : 'courier'
}

// One instanced, vertex-coloured chassis per silhouette. Moving wheels,
// lamps and the animated rider are shared across the range.
export class TwoWheelerGeometry extends BufferGeometry {
    constructor(style: Style) {
        super()
        const { axle, radius, fit } = frames[style]
        const { seat, hand, crank } = fit
        const petrol = style === 'sport' || style === 'roadster'
        const open = !petrol && style !== 'commuter'
        const thin = style === 'step' || style === 'courier'
        const ink = '#1a212a',
            rubber = '#242528',
            alloy = '#b1b7bd',
            steel = '#565e66'
        const paint = {
            sport: '#c74739',
            roadster: '#284f72',
            commuter: '#498887',
            scooter: '#e2ded2',
            step: '#88bbbc',
            courier: '#466792',
        }[style]
        const parts: BufferGeometry[] = []
        function add(part: BufferGeometry, tint: string) {
            const geom = part.index ? part.toNonIndexed() : part
            const n = geom.getAttribute('position').count
            const colors = new Float32Array(n * 3)
            const color = new Color(tint)
            for (let i = 0; i < n; i++) color.toArray(colors, i * 3)
            geom.setAttribute('color', new Float32BufferAttribute(colors, 3))
            parts.push(geom)
        }
        function box(x: number, y: number, z: number, l: number, h: number, w: number, c: string) {
            add(new BoxGeometry(l, h, w).translate(x, y, z), c)
        }
        function tube(x: number, y: number, u: number, v: number, z: number, r: number, c: string) {
            add(
                new CylinderGeometry(r, r, Math.hypot(u - x, v - y), 8)
                    .rotateZ(-Math.atan2(u - x, v - y))
                    .translate((x + u) / 2, (y + v) / 2, z),
                c,
            )
        }
        function panel(points: number[][], width: number, color: string) {
            const outline = new Shape()
            points.forEach(([x, y], i) => (i ? outline.lineTo(x, y) : outline.moveTo(x, y)))
            outline.closePath()
            add(
                new ExtrudeGeometry(outline, {
                    depth: width,
                    bevelThickness: 0.022,
                    bevelSize: 0.018,
                    bevelSegments: 2,
                }).translate(0, 0, -width / 2),
                color,
            )
        }
        const top = seat.y
        const tail = -axle - 0.09
        const raised = style === 'sport' ? 0.15 : 0.03
        panel(
            [
                [tail, top + raised - 0.07],
                [-0.24, top - 0.14],
                [0.01, top - 0.11],
                [0, top - 0.035],
                [-0.3, top - 0.032],
                [tail, top + raised],
            ],
            0.235,
            rubber,
        )
        panel(
            [
                [tail, top + raised - 0.09],
                [-0.32, top - 0.22],
                [-0.14, 0.36],
                [0.015, 0.36],
                [-0.03, top - 0.12],
                [-0.28, top - 0.115],
            ],
            0.207,
            paint,
        )
        for (const side of [-1, 1]) {
            const z = side * (thin ? 0.065 : 0.102)
            tube(axle, radius, 0.423, hand.y, z, 0.024, alloy)
            tube(axle, radius, axle - 0.073, radius + 0.204, z, 0.032, steel)
            tube(-axle, radius, -0.09, 0.35, z, 0.035, steel)
            tube(-axle, radius, -0.382, top - 0.1, z, 0.019, alloy)
            tube(-axle, radius, -axle + 0.076, radius + 0.131, z, 0.031, ink)
            tube(0.43, hand.y, 0.49, hand.y + 0.155, side * 0.223, 0.009, ink)
            add(
                new SphereGeometry(1, 10, 6)
                    .scale(0.024, 0.048, 0.071)
                    .translate(0.49, hand.y + 0.155, side * 0.223),
                ink,
            )
            box(crank.x, crank.y - 0.014, side * 0.168, 0.113, 0.028, 0.12, rubber)
        }
        add(
            new TorusGeometry(radius + 0.021, thin ? 0.036 : 0.06, 6, 14, 1.99)
                .scale(1, 1, 1.34)
                .rotateZ(0.68)
                .translate(axle, radius, 0),
            paint,
        )
        box(0.4, hand.y, 0, 0.036, 0.035, 0.636, ink)
        if (open) {
            box(0.116, 0.239, 0, 0.57, 0.067, 0.32, ink)
            panel(
                [
                    [0.254, 0.236],
                    [0.387, 0.264],
                    [0.515, hand.y - 0.121],
                    [0.391, hand.y - 0.165],
                ],
                style === 'step' ? 0.065 : 0.246,
                paint,
            )
            box(-0.157, 0.455, 0, 0.218, 0.351, 0.217, style === 'step' ? steel : paint)
            if (thin) {
                box(-0.602, top + 0.06, 0, 0.36, 0.036, 0.286, steel)
                if (style === 'step') {
                    box(0.62, 0.745, 0, 0.246, 0.023, 0.334, ink)
                    for (const side of [-1, 1]) {
                        tube(0.45, 0.69, 0.62, 0.746, 0.065 * side, 0.012, ink)
                        for (const end of [-1, 1])
                            box(0.62 + 0.12 * end, 0.807, 0.161 * side, 0.012, 0.13, 0.012, ink)
                    }
                    for (let j = 0; j < 4; j++) {
                        for (const side of [-1, 1]) {
                            box(0.62, 0.755 + j * 0.038, 0.165 * side, 0.26, 0.01, 0.01, steel)
                            box(0.62 + side * 0.125, 0.755 + j * 0.038, 0, 0.01, 0.01, 0.33, steel)
                        }
                    }
                }
            } else
                panel(
                    [
                        [-0.71, 0.696],
                        [-0.26, 0.426],
                        [-0.05, 0.356],
                        [-0.07, 0.667],
                    ],
                    0.29,
                    paint,
                )
        } else {
            panel(
                [
                    [-0.115, 0.31],
                    [0.27, 0.31],
                    [0.436, 0.717],
                    [0.21, 0.78],
                    [-0.093, 0.676],
                ],
                0.273,
                ink,
            )
            add(
                new SphereGeometry(1, 18, 10)
                    .scale(0.26, 0.149, 0.187)
                    .translate(0.194, top - 0.034, 0),
                paint,
            )
            if (petrol) {
                for (let i = 0; i < 5; i++)
                    box(0.143, 0.465 + i * 0.036, 0, 0.214, 0.013, 0.341, steel)
                tube(-axle, 0.425, -0.127, 0.308, 0.177, 0.06, alloy)
                add(
                    new CylinderGeometry(0.106, 0.106, 0.352, 16)
                        .rotateX(Math.PI / 2)
                        .translate(0, 0.418, 0),
                    steel,
                )
            } else box(0.108, 0.5, 0, 0.276, 0.306, 0.327, paint)
            if (style === 'sport')
                panel(
                    [
                        [0.165, 0.335],
                        [0.308, 0.334],
                        [0.422, 0.675],
                        [0.693, 0.901],
                        [0.52, 1.019],
                        [0.247, 0.706],
                    ],
                    0.351,
                    paint,
                )
        }
        add(
            new SphereGeometry(1, 12, 8)
                .scale(0.121, 0.083, 0.145)
                .translate(0.495, hand.y - 0.064, 0),
            style === 'roadster' ? ink : paint,
        )
        this.copy(mergeGeometries(parts))
    }
}
