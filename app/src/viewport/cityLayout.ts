import { Object3D, Matrix4 } from 'three'
import { toThree } from '@/lib/coords'
import type { Layers, MapProps } from './RoadNetworkMesh'
import { sequence } from './textures'

type Batch = { matrix: Matrix4; color: string }[]
// One-metre cells. Rasterize the actual triangles in horizontal strips, including kerbs.
class Ground {
    rows = new Map<number, Set<number>>()
    occupy(x: number, z: number) {
        let row = this.rows.get(z)
        if (!row) this.rows.set(z, (row = new Set()))
        row.add(x)
    }
    triangles(v: Float32Array) {
        for (let i = 0; i < v.length; i += 9) {
            const a = v[i + 2],
                b = v[i + 5],
                c = v[i + 8]
            for (let z = Math.floor(Math.min(a, b, c)); z <= Math.max(a, b, c); z++) {
                let lo = Infinity,
                    hi = -Infinity
                for (let j = 0; j < 9; j += 3) {
                    const k = i + ((j + 3) % 9),
                        x = v[i + j],
                        y = v[i + j + 2],
                        dy = v[k + 2] - y
                    if (y >= z && y <= z + 1) {
                        lo = Math.min(lo, x)
                        hi = Math.max(hi, x)
                    }
                    if (!dy) continue
                    for (let t = z; t <= z + 1; t++) {
                        const f = (t - y) / dy
                        if (f < 0 || f > 1) continue
                        const u = x + f * (v[k] - x)
                        lo = Math.min(lo, u)
                        hi = Math.max(hi, u)
                    }
                }
                for (let x = Math.floor(lo); x <= hi; x++) this.occupy(x, z)
            }
        }
    }
    // Expand both local axes by a cell half-diagonal so thin rotated objects never slip through.
    reserve(x: number, z: number, w: number, d: number, angle = 0, force = false) {
        const s = Math.sin(angle),
            c = Math.cos(angle)
        const dx = (Math.abs(c) * w + Math.abs(s) * d) / 2,
            dz = (Math.abs(s) * w + Math.abs(c) * d) / 2
        const cells: number[] = []
        for (let j = Math.floor(z - dz); j <= z + dz; j++) {
            const row = this.rows.get(j)
            for (let i = Math.floor(x - dx); i <= x + dx; i++) {
                const u = i + 0.5 - x,
                    v = j + 0.5 - z
                if (
                    Math.abs(u * c - v * s) > w / 2 + 0.708 ||
                    Math.abs(u * s + v * c) > d / 2 + 0.708
                )
                    continue
                if (!force && row?.has(i)) return false
                cells.push(i, j)
            }
        }
        for (let i = 0; i < cells.length; i += 2) this.occupy(cells[i], cells[i + 1])
        return true
    }
}

export function cityLayout({ view, center, layers }: MapProps & Layers) {
    const grid = new Ground(),
        random = sequence(173)
    for (const layer of layers) grid.triangles(layer.positions)
    for (const point of Object.values(view.junction_centers)) {
        const v = toThree(point).sub(center)
        grid.reserve(v.x, v.z, 39, 39, 0, true)
    }
    for (const signal of view.signals) {
        const v = toThree(signal.position).sub(center)
        grid.reserve(v.x, v.z, 16, 16, 0, true)
    }
    for (const cross of view.crosswalks) {
        const v = toThree(cross.center).sub(center)
        grid.reserve(v.x, v.z, cross.length + 10, cross.width + 10, cross.heading, true)
        for (const line of [cross.centerline, ...(cross.contours ?? [])]) {
            if (!line) continue
            const points = line.map((p) => toThree(p).sub(center))
            const xs = points.map((p) => p.x),
                zs = points.map((p) => p.z)
            const l = Math.min(...xs),
                r = Math.max(...xs),
                t = Math.min(...zs),
                b = Math.max(...zs)
            grid.reserve((l + r) / 2, (b + t) / 2, r - l + 6, b - t + 6, 0, true)
        }
    }
    const batches: Record<'glass' | 'stone' | 'solid' | 'pole' | 'light' | 'leaf' | 'wood', Batch> =
        {
            glass: [],
            stone: [],
            solid: [],
            pole: [],
            light: [],
            leaf: [],
            wood: [],
        }
    const base = view.bounds_min.z - center.y - 0.24
    const obj = new Object3D()
    function add(
        batch: Batch,
        color: string,
        x: number,
        z: number,
        y: number,
        w: number,
        d: number,
        h: number,
        a = 0,
        tilt = 0,
    ) {
        obj.position.set(x, base + y, z)
        obj.scale.set(w, h, d)
        obj.rotation.set(0, a, tilt, 'YXZ')
        obj.updateMatrix()
        batch.push({ matrix: obj.matrix.clone(), color })
    }
    const { glass, stone, solid, leaf, pole, wood, light } = batches
    function building(x: number, z: number, a: number, back: boolean) {
        const w = 12 + Math.floor(random() * 5) * 3,
            d = 12 + Math.floor(random() * 4) * 3
        if (!grid.reserve(x, z, w + 4, d + 4, a)) return
        const floors = 3 + Math.floor(random() ** 2 * (back ? 15 : 6))
        const h = 3.4 * floors,
            facade = random() < 0.36 ? glass : stone
        const color = ['#f5efe1', '#bac9d0', '#fcfafa', '#d3c6b3', '#93a4b0'][
            Math.floor(random() * 5)
        ]
        const setback = random() < 0.48 ? 3 : 0
        add(glass, '#c2cfd4', x, z, 1.86, w + 1, d + 1, 3.72, a)
        add(solid, '#8a939b', x, z, 3.83, w + 1.6, d + 1.6, 0.27, a)
        add(facade, color, x, z, 3.92 + h / 2, w, d, h, a)
        if (setback) {
            add(solid, '#71808a', x, z, h + 4, w + 0.18, d + 0.18, 0.35, a)
            add(glass, '#d3dfe6', x, z, h + 5.7, w - 3, d - 3, 3.4, a)
        }
        const roof = h + 4 + (setback ? 3.4 : 0)
        add(solid, '#c3c4bf', x, z, roof, w - setback + 0.45, d - setback + 0.45, 0.49, a)
        add(solid, '#727b81', x, z, roof + 0.25, w - setback - 0.34, d - setback - 0.34, 0.05, a)
        add(solid, '#a5adb1', x, z, roof + 1, w * 0.3, d * 0.36, 2, a)
        for (const side of [-1, 1]) {
            const dx = side * (w / 2 + 0.07)
            add(
                solid,
                color,
                x + dx * Math.cos(a),
                z - dx * Math.sin(a),
                4 + h / 2,
                0.24,
                d * 0.13,
                h,
                a,
            )
        }
    }
    function greens(x: number, z: number) {
        const size = 0.72 + 0.28 * random()
        if (!grid.reserve(x, z, 6 * size, 6 * size)) return
        const h = (6.7 + random() * 2.8) * size
        add(wood, '#625343', x, z, h * 0.31, 0.29, 0.29, h * 0.62)
        for (let j = 0; j < 4; j++) {
            const turn = j * 2.4
            add(
                wood,
                '#625343',
                x + 0.53 * Math.cos(turn),
                z - 0.53 * Math.sin(turn),
                h * (0.49 + j * 0.036),
                0.118,
                0.118,
                2.5,
                turn,
                -0.44,
            )
        }
        const tint = ['#668943', '#7ca061', '#9cae52', '#5a915f'][Math.floor(random() * 4)]
        for (let i = 0; i < 10; i++) {
            const a = i * 2.4,
                r = (i < 6 ? 1.13 : 0.48) * size
            const k = size * (1.75 + random() * 1.07)
            add(
                leaf,
                i % 3 === 0 ? '#95ad63' : tint,
                x + Math.sin(a) * r,
                z + Math.cos(a) * r,
                h * (0.54 + 0.034 * i),
                k,
                k * 0.96,
                k * 1.04,
                a,
                random() * 1.12,
            )
        }
        add(leaf, '#739e54', x, z, 0.46, 2.7 * size, 1.9 * size, 1.32, random() * 5)
    }
    function lamp(x: number, z: number, a: number) {
        if (!grid.reserve(x, z, 1, 3, a)) return
        const metal = '#7e8d95'
        add(pole, metal, x, z, 3.7, 0.13, 0.13, 7.4)
        add(pole, '#4c575e', x, z, 0.54, 0.24, 0.24, 1.08)
        const dx = Math.sin(a),
            dz = Math.cos(a)
        add(solid, metal, x - 0.6 * dx, z - 0.6 * dz, 7.36, 0.11, 1.24, 0.12, a)
        add(solid, '#394653', x - dx, z - dz, 7.38, 0.39, 0.84, 0.15, a)
        add(light, '#ffffff', x - dx, z - dz, 7.25, 0.35, 0.78, 0.12, a)
    }
    // Sample outer boundaries by distance. The grid rejects inner lanes and blocked lots.
    const lots: { x: number; z: number; a: number }[] = []
    const roads = view.road_surfaces.filter((s) => !s.key.opposite && !s.is_junction_lane)
    roads.sort((a, b) => Number(b.kind === 'sidewalk') - Number(a.kind === 'sidewalk'))
    for (const s of roads) {
        const edge = s.outer_boundary
        let next = 3,
            index = 0
        for (let i = 1; i < edge.length; i++) {
            const p = toThree(edge[i - 1]).sub(center),
                q = toThree(edge[i]).sub(center)
            const len = p.distanceTo(q)
            if (!len) continue
            const normal = q.clone().sub(toThree(s.inner_boundary[i]).sub(center))
            const a = Math.atan2(normal.x, normal.z)
            for (; next < len; next += 9, index++) {
                const v = p.clone().lerp(q, next / len)
                const dx = Math.sin(a),
                    dz = Math.cos(a)
                if (index % 3 === 0) lamp(v.x + dx * 2.3, v.z + dz * 2.3, a)
                else greens(v.x + dx * 3.9, v.z + dz * 3.9)
                lots.push({ x: v.x, z: v.z, a })
            }
            next -= len
        }
    }
    for (const distance of [20, 46, 74, 104]) {
        for (const { x, z, a } of lots) {
            const r = distance + random() * 5
            building(x + r * Math.sin(a), z + r * Math.cos(a), a, distance > 30)
        }
    }
    return batches
}
