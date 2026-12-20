import { BufferGeometry, Float32BufferAttribute } from 'three'

// Horizontal cross sections in footprint units. +X points towards the hood.
type Section = [height: number, rear: number, front: number, halfWidth: number, bevel: number]
export class VehicleGeometry extends BufferGeometry {
    constructor(part: 'body' | 'glass') {
        super()
        const sections: Section[] =
            part === 'body'
                ? [
                      [0.13, -0.46, 0.47, 0.445, 0.04],
                      [0.245, -0.497, 0.5, 0.483, 0.034],
                      [0.48, -0.5, 0.495, 0.5, 0.025],
                      [0.54, -0.49, 0.466, 0.49, 0.022],
                      [0.616, -0.459, 0.296, 0.448, 0.027],
                  ]
                : [
                      [0.59, -0.406, 0.303, 0.45, 0.03],
                      [0.68, -0.34, 0.226, 0.43, 0.023],
                      [0.94, -0.222, 0.078, 0.366, 0.028],
                      [0.969, -0.2, 0.049, 0.337, 0.03],
                  ]
        const points: number[] = []
        const faces: number[] = []
        for (const [y, rear, front, w, d] of sections) {
            const base = points.length / 3
            points.push(
                front,
                y,
                -w + d * 2,
                front,
                y,
                w - d * 2,
                front - d,
                y,
                w,
                rear + d,
                y,
                w,
                rear,
                y,
                w - d * 2,
                rear,
                y,
                -w + d * 2,
                rear + d,
                y,
                -w,
                front - d,
                y,
                -w,
            )
            if (base)
                for (let i = 0; i < 8; i++) {
                    const a = base + i,
                        b = base + ((i + 1) % 8)
                    faces.push(a - 8, a, b, b, b - 8, a - 8)
                }
        }
        const end = points.length / 3 - 8
        for (let i = 1; i < 7; i++) faces.push(0, i, i + 1, end, end + i + 1, end + i)
        this.setAttribute('position', new Float32BufferAttribute(points, 3))
        this.setIndex(faces)
        this.computeVertexNormals()
    }
}
