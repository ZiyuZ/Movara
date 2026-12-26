import {
    BoxGeometry,
    BufferGeometry,
    Color,
    CylinderGeometry,
    Float32BufferAttribute,
    LatheGeometry,
    TorusGeometry,
    Vector2,
} from 'three'
import { mergeGeometries } from 'three/addons/utils/BufferGeometryUtils.js'

// Horizontal sections of the cabin. +X points down the bonnet.
type Section = [height: number, rear: number, front: number, width: number, bevel: number]
const windows: Section[] = [
    [0.58, -0.389, 0.29, 0.454, 0.036],
    [0.657, -0.35, 0.237, 0.441, 0.031],
    [0.885, -0.25, 0.104, 0.389, 0.028],
    [0.948, -0.214, 0.061, 0.357, 0.023],
    [0.958, -0.2, 0.047, 0.333, 0.021],
]
const roof: Section[] = [
    [0.935, -0.228, 0.075, 0.376, 0.024],
    [0.965, -0.211, 0.059, 0.356, 0.031],
    [0.991, -0.17, 0.021, 0.31, 0.034],
    [1, -0.132, -0.023, 0.231, 0.038],
]

export class VehicleGeometry extends BufferGeometry {
    constructor(part: 'body' | 'glass') {
        super()
        const points: number[] = [],
            faces: number[] = []
        function loft(rings: number[][]) {
            const n = rings[0].length / 3,
                start = points.length / 3
            for (const ring of rings) {
                const base = points.length / 3
                points.push(...ring)
                if (base === start) continue
                for (let i = 0; i < n; i++) {
                    const a = base + i,
                        b = base + ((i + 1) % n)
                    faces.push(a - n, a, b, b, b - n, a - n)
                }
            }
            const end = points.length / 3 - n
            for (let i = 1; i < n - 1; i++)
                faces.push(start, start + i, start + i + 1, end, end + i + 1, end + i)
        }
        function canopy([y, r, f, w, b]: Section) {
            return [
                f,
                y,
                -w + 2 * b,
                f,
                y,
                w - 2 * b,
                f - b,
                y,
                w,
                r + b,
                y,
                w,
                r,
                y,
                w - 2 * b,
                r,
                y,
                -w + 2 * b,
                r + b,
                y,
                -w,
                f - b,
                y,
                -w,
            ]
        }
        if (part === 'glass') loft(windows.map(canopy))
        else {
            // Cut the fender lips into the silhouette. Recess the inner skin
            // behind the wheel instead of drawing tyres on top of a solid door.
            const stations = [-0.5, -0.492, -0.465, -0.428, 0, 0.428, 0.465, 0.492, 0.5]
            for (const hub of [-0.32, 0.32]) {
                for (let k = 0; k <= 10; k++)
                    stations.push(hub + 0.09 * Math.cos((k * Math.PI) / 10))
                stations.push(hub - 0.093, hub + 0.093)
            }
            loft(
                stations
                    .sort((a, b) => b - a)
                    .map((x) => {
                        const end = Math.max(0, (Math.abs(x) - 0.43) / 0.07)
                        const inset = Math.abs(Math.abs(x) - 0.32) / 0.09
                        const sill =
                            inset <= 1.0001
                                ? 0.206 + 0.238 * Math.sqrt(Math.max(0, 1 - inset * inset))
                                : 0.126 + end ** 3 * 0.114
                        const belt = 0.532 - 0.04 * end ** 2
                        const w = 0.499 - 0.048 * end ** 3
                        const hood = 0.623 - 0.075 * end ** 2 - Math.max(0, x - 0.21) * 0.095
                        const half = [
                            x,
                            0.127,
                            -0.336,
                            x,
                            sill,
                            -0.36,
                            x,
                            sill + 0.012,
                            -w + 0.009,
                            x,
                            sill + 0.029,
                            -w,
                            x,
                            belt - 0.023,
                            -w,
                            x,
                            belt,
                            -w + 0.01,
                            x,
                            hood - 0.008,
                            -w + 0.042,
                            x,
                            hood,
                            -w + 0.064,
                        ]
                        const profile = half.slice()
                        for (let k = half.length - 3; k >= 0; k -= 3)
                            profile.push(x, half[k + 1], -half[k + 2])
                        return profile
                    }),
            )
            loft(roof.map(canopy))
            for (const side of [-1, 1]) {
                for (const edge of [-1, 1]) {
                    loft(
                        windows.map(([y, r, f, w, b]) => {
                            const x = edge > 0 ? f - b : r + b
                            const v = edge > 0 ? 0.012 : 0.028
                            const z = side * w
                            return [
                                x + v,
                                y,
                                z - 0.007,
                                x + v,
                                y,
                                z + 0.007,
                                x - v,
                                y,
                                z + 0.007,
                                x - v,
                                y,
                                z - 0.007,
                            ]
                        }),
                    )
                }
            }
        }
        this.setAttribute('position', new Float32BufferAttribute(points, 3))
        this.setIndex(faces)
        this.computeVertexNormals()
    }
}

// Bake each moving wheel into one shared geometry. Local Z is the axle axis.
export class WheelGeometry extends BufferGeometry {
    constructor(bike: boolean) {
        super()
        const parts: BufferGeometry[] = []
        function add(mesh: BufferGeometry, hex: string) {
            const color = new Color(hex)
            const n = mesh.getAttribute('position').count
            const values = new Float32Array(n * 3)
            for (let i = 0; i < n; i++) color.toArray(values, 3 * i)
            mesh.setAttribute('color', new Float32BufferAttribute(values, 3))
            parts.push(mesh)
        }
        function hub(radius: number, width: number, hex: string) {
            add(new CylinderGeometry(radius, radius, width, 20).rotateX(Math.PI / 2), hex)
        }
        if (bike) {
            add(new TorusGeometry(0.47, 0.03, 7, 36), '#201f1f')
            add(new TorusGeometry(0.436, 0.012, 5, 36), '#9da7ae')
            hub(0.035, 0.155, '#32383e')
            for (let i = 0; i < 12; i++)
                add(
                    new BoxGeometry(0.865, 0.003, 0.003)
                        .rotateY(i % 2 === 0 ? 0.065 : -0.065)
                        .rotateZ((i * Math.PI) / 12),
                    '#858d90',
                )
            add(new BoxGeometry(0.097, 0.029, 0.018).translate(0.334, 0, 0), '#f5ad42')
        } else {
            const contour = [
                [0.335, -0.46],
                [0.4, -0.5],
                [0.472, -0.445],
                [0.5, -0.335],
                [0.5, 0.335],
                [0.472, 0.445],
                [0.4, 0.5],
                [0.335, 0.46],
            ]
            add(
                new LatheGeometry(
                    contour.map(([x, y]) => new Vector2(x, y)),
                    32,
                ).rotateX(Math.PI / 2),
                '#1c1d20',
            )
            hub(0.349, 0.808, '#242931')
            hub(0.222, 0.829, '#646669')
            hub(0.092, 0.976, '#a0abb3')
            for (const sign of [-1, 1]) {
                add(new TorusGeometry(0.337, 0.017, 6, 32).translate(0, 0, 0.46 * sign), '#c4cace')
                for (let j = 0; j < 5; j++)
                    for (const k of [-1, 1]) {
                        add(
                            new BoxGeometry(0.298, 0.037, 0.04)
                                .rotateZ(k * 0.21)
                                .translate(0.201, k * 0.045, sign * 0.45)
                                .rotateZ(j * Math.PI * 0.4),
                            '#b2b8be',
                        )
                    }
            }
        }
        const result = mergeGeometries(parts)
        this.copy(result)
        for (const g of parts) g.dispose()
        result.dispose()
    }
}
