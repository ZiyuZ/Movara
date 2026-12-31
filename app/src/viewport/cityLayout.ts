import { roadSections, openCorridors, protectedFrontage, stationBays, clearBay } from './cityBounds'
import { Object3D, Matrix4, Color } from 'three'
import { species } from '../lib/streetFiles'
import { streetTree, type TreeSpecimen } from './foliage'
import { toThree } from '@/lib/coords'
import type { MapProps } from './RoadNetworkMesh'
import type { SitePlan } from './streetscape'
import { sequence } from './textures'

export type Batch = { matrix: Matrix4; color: string }[]
// One-metre cells. Rasterize the actual triangles in horizontal strips, including kerbs.
class Ground {
    constructor(private corridors: ReturnType<typeof openCorridors>) {}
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
        if (!force && protectedFrontage(this.corridors, x, z, w, d, angle)) return false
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

export type LayoutInput = {
    view: Pick<
        MapProps['view'],
        | 'road_surfaces'
        | 'bounds_min'
        | 'bounds_max'
        | 'crosswalks'
        | 'signals'
        | 'junction_centers'
    >
    center: MapProps['center']
    layers: { positions: Float32Array }[]
}
export function cityLayout({ view, center, layers }: LayoutInput, detailed: boolean) {
    const sections = roadSections(view.road_surfaces)
    const corridors = openCorridors(sections, center)
    const grid = new Ground(corridors),
        random = sequence(173)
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
    const site: SitePlan = { plots: [], outlets: [], beds: [], shadows: [], lamps: [] }
    const planting = sequence(817),
        details = sequence(320),
        architecture = sequence(8173)
    const batches: Record<
        | 'skyline'
        | 'grass'
        | 'glass'
        | 'stone'
        | 'seat'
        | 'utility'
        | 'hydrant'
        | 'proxy'
        | 'proxyPole'
        | 'solid'
        | 'pole'
        | 'light'
        | 'leaf'
        | 'crown'
        | 'wood'
        | 'pot'
        | 'transit'
        | 'screen'
        | 'shop',
        Batch
    > = {
        skyline: [],
        grass: [],
        glass: [],
        stone: [],
        seat: [],
        utility: [],
        hydrant: [],
        proxy: [],
        proxyPole: [],
        solid: [],
        pole: [],
        light: [],
        leaf: [],
        wood: [],
        crown: [],
        pot: [],
        transit: [],
        screen: [],
        shop: [],
    }
    const trees = species.map((): Batch => [])
    const base = view.bounds_min.z - center.y - 0.06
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
    const { glass, stone, solid, leaf, pole, wood, light, pot } = batches
    const finish = sequence(1632)
    function building(x: number, z: number, a: number, distance: number) {
        const back = distance > 30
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
        add(glass, finish() < 0.52 ? '#b4c5cf' : '#ded7cb', x, z, 1.86, w + 1, d + 1, 3.72, a)
        add(solid, '#8a939b', x, z, 3.83, w + 1.6, d + 1.6, 0.27, a)
        add(facade, color, x, z, 3.92 + h / 2, w, d, h, a)
        if (setback) {
            add(solid, '#71808a', x, z, h + 4, w + 0.18, d + 0.18, 0.35, a)
            add(glass, '#d3dfe6', x, z, h + 5.7, w - 3, d - 3, 3.4, a)
        }
        if (!back) {
            // Break up the facade plane with projecting spandrels or vertical fins.
            if (architecture() < 0.5) {
                for (let floor = 1; floor < floors; floor++)
                    add(
                        solid,
                        facade === glass ? '#8f9da4' : '#b9b6ae',
                        x,
                        z,
                        3.92 + floor * 3.4,
                        0.58 + w,
                        0.58 + d,
                        0.21,
                        a,
                    )
            } else {
                for (const side of [-1, 1]) {
                    for (let i = 0; i <= w / 3; i += 2) {
                        const u = i * 3 - w / 2,
                            t = side * (d / 2 + 0.16)
                        add(
                            solid,
                            color,
                            x + u * Math.cos(a) + t * Math.sin(a),
                            z - u * Math.sin(a) + t * Math.cos(a),
                            3.92 + h / 2,
                            0.26,
                            0.45,
                            h,
                            a,
                        )
                    }
                }
            }
            const c = Math.cos(a),
                s = Math.sin(a)
            const front = (u: number, out: number) =>
                [x + c * u - s * (d / 2 + out), z - s * u - c * (d / 2 + out)] as const
            // Shallow bay frames and screened service risers stay inside
            // the same setback as the entrance canopy.
            if (facade === stone && finish() < 0.65) {
                const panel = finish() < 0.5 ? '#836650' : '#555f64'
                const u = (finish() < 0.5 ? -1 : 1) * (w / 2 - 1.45)
                add(solid, panel, ...front(u, 0.21), 3.92 + h / 2, 2.52, 0.52, h, a)
                for (let k = 0; k < floors; k++) {
                    const y = 3.92 + (k + 0.46) * 3.4
                    add(solid, '#333b40', ...front(u, 0.49), y, 2.08, 0.08, 1.72, a)
                    for (let slat = -2; slat <= 2; slat++)
                        add(
                            solid,
                            '#9b978a',
                            ...front(u, 0.59),
                            y + slat * 0.34,
                            2.16,
                            0.19,
                            0.082,
                            a,
                        )
                }
            }
            // Individual recessed storefront bays, canopy and entrance frames.
            const trim = details() < 0.5 ? '#43515b' : '#675748'
            const canopy = details() < 0.4 ? '#58676b' : '#776453'
            const [doorX, doorZ] = front(0, 1.8)
            site.lamps.push({
                x: doorX, z: doorZ, a, radius: 10, intensity: 0.62, storefront: true,
            })
            const bays = w / 3
            for (let i = 0; i <= bays; i++)
                add(solid, trim, ...front(i * 3 - w / 2, 0.56), 1.7, 0.19, 0.19, 3.4, a)
            add(solid, trim, ...front(0, 0.59), 0.16, w + 1, 0.18, 0.32, a)
            add(solid, canopy, ...front(0, 1.07), 3.16, 5.8, 1.77, 0.28, a)
            add(solid, '#ced1c8', ...front(0, 1.08), 3, 5.46, 1.62, 0.06, a)
            add(solid, '#375364', ...front(0, 0.72), 1.45, 3.2, 0.16, 2.9, a)
            for (const side of [-1, 1])
                add(solid, '#c0bdaf', ...front(side * 0.22, 0.87), 1.12, 0.04, 0.08, 0.69, a)
            if (detailed || distance < 25) {
                add(solid, trim, ...front(0, 0.76), 3.61, 5.7, 0.2, 0.56, a)
                add(batches.shop, '#ffffff', ...front(0, 0.875), 3.61, 4.32, 0.022, 0.49, a)
            }
            for (const u of [-1.55, 0, 1.55])
                add(solid, '#a1a9a6', ...front(u, 0.82), 1.46, 0.08, 0.09, 2.92, a)
            for (const side of [-1, 1]) {
                const [px, pz] = front(side * 3.54, 1.35)
                if (details() < 0.78) planter(px, pz, a)
            }
            if (details() < 0.78) {
                const side = architecture() < 0.5 ? 1 : -1
                const [bx, bz] = front(side * w * 0.3, 4.5)
                if (grid.reserve(bx, bz, 5.6, 2.2, a)) {
                    if (architecture() < 0.6) hedge(bx, bz, a, 4.8)
                    else bench(bx, bz, a)
                }
            }
        }
        const roof = h + 4 + (setback ? 3.4 : 0)
        site.plots.push({
            x,
            z,
            a,
            w: w + 1,
            d: d + 1,
            height: roof + 2,
            frontage: back ? 0 : distance,
        })
        add(solid, '#c3c4bf', x, z, roof, w - setback + 0.45, d - setback + 0.45, 0.49, a)
        add(solid, '#727b81', x, z, roof + 0.25, w - setback - 0.34, d - setback - 0.34, 0.05, a)
        add(solid, '#a5adb1', x, z, roof + 1, w * 0.3, d * 0.36, 2, a)
        for (const side of [-1, 1]) {
            if (detailed) {
                const rw = w - setback,
                    rd = d - setback
                const roofPart = (
                    u: number,
                    t: number,
                    y: number,
                    width: number,
                    depth: number,
                    height: number,
                    color: string,
                ) =>
                    add(
                        solid,
                        color,
                        x + u * Math.cos(a) + t * Math.sin(a),
                        z - u * Math.sin(a) + t * Math.cos(a),
                        roof + y,
                        width,
                        depth,
                        height,
                        a,
                    )
                roofPart(0, side * rd * 0.5, 0.47, rw + 0.12, 0.12, 0.44, '#c8c9c4')
                roofPart(side * rw * 0.5, 0, 0.47, 0.12, rd, 0.44, '#c8c9c4')
                roofPart(side * rw * 0.32, 0, 0.77, 1.65, 2.8, 1, '#b3bbb9')
                for (const t of [-0.68, 0.68]) {
                    const u = side * rw * 0.32
                    add(
                        pole,
                        '#38454c',
                        x + u * Math.cos(a) + t * Math.sin(a),
                        z - u * Math.sin(a) + t * Math.cos(a),
                        roof + 1.31,
                        1.29,
                        1.29,
                        0.1,
                    )
                }
            }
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
    function bench(x: number, z: number, a: number) {
        add(batches.seat, '#ffffff', x, z, 0, 0.86, 0.87, 1, a)
        const at = (u: number, t: number) =>
            [x + u * Math.cos(a) + t * Math.sin(a), z - u * Math.sin(a) + t * Math.cos(a)] as const
        const metal = '#424e53'
        for (const u of [-0.82, 0.82]) {
            add(batches.proxy, metal, ...at(u, 0), 0.2, 0.09, 0.49, 0.4, a)
            add(batches.proxy, metal, ...at(u, 0.25), 0.56, 0.08, 0.08, 0.68, a)
        }
        for (let j = 0; j < 4; j++)
            add(batches.proxy, '#ac7750', ...at(0, -0.225 + 0.14 * j), 0.44, 2.12, 0.12, 0.08, a)
        for (let j = 0; j < 3; j++)
            add(batches.proxy, '#b68055', ...at(0, 0.19), 0.6 + 0.125 * j, 2.12, 0.06, 0.105, a)
        site.shadows.push({ x, z, w: 1.95, d: 0.6, a })
        for (const side of [-1, 1]) planter(...at(side * 1.85, 0), a)
    }
    function shrub(x: number, z: number, y: number, r: number, color: string) {
        for (let i = 0; i < 5; i++) {
            const b = planting() * Math.PI * 2,
                k = r * (0.7 + planting() * 0.36)
            add(
                leaf,
                color,
                x + Math.sin(b) * r * 0.27,
                z + Math.cos(b) * r * 0.27,
                y + (i === 0 ? 0.54 : 0.32) * r,
                k,
                k,
                k * 0.96,
                b,
                planting() * 0.45,
            )
        }
    }
    function planter(x: number, z: number, a: number) {
        const h = 0.54 + details() * 0.18
        add(pot, details() < 0.5 ? '#b3aba1' : '#73594b', x, z, h / 2, 0.86, 0.86, h, a)
        add(pot, '#403630', x, z, h, 0.78, 0.78, 0.04, a)
        shrub(x, z, h, 0.85 + details() * 0.26, details() < 0.4 ? '#925747' : '#688043')
        site.shadows.push({ x, z, w: 0.83, d: 0.83, a })
    }
    function hedge(x: number, z: number, a: number, w: number) {
        add(solid, '#a9a69b', x, z, 0.2, w, 1.36, 0.4, a)
        add(solid, '#504638', x, z, 0.405, w - 0.19, 1.16, 0.04, a)
        site.shadows.push({ x, z, w, d: 1.36, a })
        const tint = planting() < 0.5 ? '#587344' : '#74904e'
        for (let i = -w / 2 + 0.6; i < w / 2 - 0.2; i += 0.85)
            shrub(x + i * Math.cos(a), z - i * Math.sin(a), 0.42, 0.81 + planting() * 0.32, tint)
    }
    function greens(x: number, z: number, a: number, tree: TreeSpecimen) {
        const { species, rnd } = tree
        const size = 0.77 + 0.23 * rnd()
        if (!grid.reserve(x, z, 6 * size, 6 * size)) return
        const h = [8.7, 7.8, 10.2, 9.4, 8.2][species] * size * (0.94 + 0.13 * rnd())
        const r = (species === 2 ? 1.98 : 2.92) * size
        const angle = rnd() * Math.PI * 2
        // A full specimen and the economical crown share the same planting station.
        add(trees[species], rnd() < 0.5 ? '#ced19d' : '#b1c7ac', x, z, 0.09, r, r, h, angle)
        add(wood, '#867467', x, z, h * 0.31, 0.28, 0.28, 0.62 * h)
        const tint = ['#678549', '#66804a', '#719756', '#74924a', '#426a46'][species]
        for (const side of [-1, 1])
            add(
                batches.crown,
                tint,
                x + side * 0.25 * r,
                z,
                h * (0.63 + 0.06 * side),
                1.25 * r,
                1.24 * r,
                h * 0.56,
                angle + side,
                0.08,
            )
        add(solid, '#534337', x, z, 0.045, 1.48, 1.48, 0.09, a)
        for (const side of [-1, 1]) {
            add(
                solid,
                '#aaa799',
                x + side * 0.81 * Math.cos(a),
                z - side * 0.81 * Math.sin(a),
                0.085,
                0.15,
                1.77,
                0.17,
                a,
            )
            add(
                solid,
                '#b6b1a7',
                x + side * 0.81 * Math.sin(a),
                z + side * 0.81 * Math.cos(a),
                0.085,
                1.47,
                0.15,
                0.17,
                a,
            )
        }
        site.beds.push({ x, z, a, w: 1.45, d: 1.45 })
        add(batches.grass, '#7a934b', x, z, 0.086, 1.45, 1.45, 1, a)
        site.shadows.push({ x, z, a, w: 0.65, d: 0.65 })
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
        site.lamps.push({ x: x - dx * 4.4, z: z - dz * 4.4, a })
        add(light, '#ffffff', x - dx, z - dz, 7.25, 0.35, 0.78, 0.12, a)
    }
    function furniture(x: number, z: number, a: number, kind: number) {
        const at = (u: number, t: number) =>
            [x + u * Math.cos(a) + t * Math.sin(a), z - u * Math.sin(a) + t * Math.cos(a)] as const
        const metal = '#445461'
        if (!grid.reserve(x, z, kind === 0 ? 6 : 3.6, kind === 0 ? 2.6 : 1.35, a)) return false
        if (kind === 0) {
            bench(x, z, a)
            add(solid, metal, x, z, 2.54, 5.48, 2.04, 0.15, a)
            add(solid, '#bbc8cb', ...at(0, -1.01), 2.51, 5.46, 0.07, 0.19, a)
            for (const side of [-1, 1]) {
                add(solid, metal, ...at(side * 2.4, 0.7), 1.25, 0.12, 0.13, 2.5, a)
                add(batches.screen, '#8fabae', ...at(side * 1.23, 0.76), 1.36, 2.28, 0.06, 2.02, a)
            }
            add(batches.transit, '#ffffff', ...at(1.48, -1.06), 2.51, 1.96, 0.06, 0.32, a)
            add(solid, metal, ...at(0, 0.73), 1.25, 0.065, 0.09, 2.5, a)
            for (const h of [0.37, 1.28, 2.34])
                add(solid, metal, ...at(0, 0.73), h, 4.8, 0.085, 0.035, a)
        } else if (kind === 1) {
            for (const side of [-1, 1]) {
                add(solid, metal, ...at(side * 0.31, 0), 0.48, 0.54, 0.52, 0.96, a)
                add(
                    solid,
                    side < 0 ? '#507a6c' : '#4077aa',
                    ...at(side * 0.31, 0),
                    1,
                    0.59,
                    0.58,
                    0.12,
                    a,
                )
                add(solid, '#152123', ...at(side * 0.31, -0.27), 0.83, 0.36, 0.04, 0.13, a)
            }
        } else if (kind === 2) {
            add(batches.hydrant, '#ffffff', x, z, 0, 1, 1, 1, a)
            add(batches.proxyPole, '#ad3c25', x, z, 0.39, 0.29, 0.29, 0.78)
            for (const h of [0.12, 0.64, 0.79])
                add(batches.proxyPole, '#cc4a30', x, z, h, 0.39, 0.39, 0.09)
            add(batches.proxy, '#b2442f', x, z, 0.47, 0.51, 0.16, 0.17, a)
            for (const side of [-1, 1])
                add(pole, '#c0b8a3', ...at(side * 0.77, 0), 0.33, 0.32, 0.32, 0.66)
        } else if (kind === 3) {
            add(batches.utility, '#ffffff', x, z, 0, 1, 1, 1, a)
            add(batches.proxy, '#909c92', x, z, 0.69, 1.28, 0.64, 1.38, a)
            add(batches.proxy, metal, x, z, 1.41, 1.35, 0.69, 0.08, a)
            for (let i = 0; i < 5; i++)
                add(batches.proxy, metal, ...at(0, -0.33), 1 - i * 0.06, 0.68, 0.04, 0.025, a)
        } else {
            for (const u of [-1.5, 0, 1.5]) add(pole, metal, ...at(u, 0), 0.51, 0.09, 0.09, 1.02)
            for (const y of [0.45, 0.98]) add(solid, metal, x, z, y, 3.15, 0.07, 0.075, a)
        }
        site.shadows.push({ x, z, a, w: kind === 0 ? 5 : 1.2, d: 0.76 })
        return true
    }
    // Reserve road-facing shelters first. Junction, crossing, signal and
    // open-end exclusions already apply. The roof must clear the whole walk.
    if (detailed) {
        const stops: { x: number; z: number }[] = []
        for (const bay of stationBays(sections, center)) {
            if (stops.some((p) => Math.hypot(p.x - bay.x, p.z - bay.z) < 76)) continue
            if (
                clearBay(layers[0].positions, bay.x, bay.z, bay.a) &&
                furniture(bay.x, bay.z, bay.a, 0)
            )
                stops.push(bay)
        }
    }
    for (const layer of layers) grid.triangles(layer.positions)
    // Sample outer boundaries by distance. The grid rejects inner lanes and blocked lots.
    const lots: { x: number; z: number; a: number }[] = []
    const roads = view.road_surfaces.filter((s) => !s.key.opposite && !s.is_junction_lane)
    roads.sort((a, b) => Number(b.kind === 'sidewalk') - Number(a.kind === 'sidewalk'))
    const spacing = 9
    for (const s of roads) {
        const treeAt = streetTree(s.key.road_id)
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
            for (; next < len; next += spacing, index++) {
                const v = p.clone().lerp(q, next / len)
                const dx = Math.sin(a),
                    dz = Math.cos(a)
                if (detailed && index % 4 === 1)
                    furniture(
                        v.x + dx * 2.08,
                        v.z + dz * 2.08,
                        a,
                        1 + ((Math.floor(index / 4) + Math.floor(Math.abs(v.x + v.z) / 19)) % 4),
                    )
                if (index % 3 === 0) lamp(v.x + dx * 3.05, v.z + dz * 3.05, a)
                else
                    greens(
                        v.x + dx * 3.9,
                        v.z + dz * 3.9,
                        a,
                        treeAt(index, Math.sign(s.key.lane_id)),
                    )
                lots.push({ x: v.x, z: v.z, a })
            }
            next -= len
        }
    }
    for (const distance of [20, 46, 74, 104]) {
        for (const { x, z, a } of lots) {
            const r = distance + random() * 5
            building(x + r * Math.sin(a), z + r * Math.cos(a), a, r)
        }
    }
    // Continue each frontage beyond the simulation boundary. Keep the outlet
    // paved without painting fictitious lanes or extending the drivable mesh.
    for (const { origin, dir, half } of corridors) {
        const treeAt = streetTree(origin.x + ',' + origin.z)
        site.outlets.push({
            x: origin.x,
            z: origin.z,
            a: Math.atan2(dir.x, dir.z),
            w: 2 * half,
            d: 180,
        })
        for (const side of [-1, 1]) {
            const nx = -side * dir.z,
                nz = side * dir.x
            const a = Math.atan2(nx, nz)
            for (let i = 0; i < 6; i++) {
                const x = origin.x + dir.x * (9 + i * 15) + nx * (half + 4)
                const z = origin.z + dir.z * (9 + i * 15) + nz * (half + 4)
                if (i % 3 === 1) lamp(x, z, a)
                else greens(x, z, a, treeAt(i, side))
            }
            for (let s = 14; s <= 110; s += 29) {
                const offset = half + 20 + random() * 3
                building(
                    origin.x + dir.x * s + nx * offset,
                    origin.z + dir.z * s + nz * offset,
                    a,
                    offset - half,
                )
            }
        }
    }
    // Fit small planted strips only after reserving all paths and buildings.
    const gardens = sequence(6352)
    for (const lot of lots) {
        if (gardens() > 0.34) continue
        const a = lot.a,
            x = lot.x + Math.sin(a) * 5.7,
            z = lot.z + Math.cos(a) * 5.7
        if (!grid.reserve(x, z, 4.8, 2.4, a)) continue
        site.beds.push({ x, z, a, w: 4.8, d: 2.4 })
        add(batches.grass, '#78914e', x, z, -0.006, 4.8, 2.4, 1, a)
        if (gardens() < 0.42) shrub(x, z, 0.2, 0.76, '#799354')
    }
    // A single unshadowed batch beyond the last detailed block. Each building
    // stays inside its tile; only the open ends can reach the outer ring.
    const far = sequence(8102)
    const rx = Math.max(
        Math.abs(view.bounds_min.x - center.x),
        Math.abs(view.bounds_max.x - center.x),
    )
    const rz = Math.max(
        Math.abs(view.bounds_min.y + center.z),
        Math.abs(view.bounds_max.y + center.z),
    )
    const pitch = Math.max(39, Math.ceil((rx + rz) / 50))
    const palette = ['#b2b6b7', '#9caaa9', '#b7b2ab', '#8d9fac', '#d3cebf']
    for (let i = -Math.floor((rx + 469) / pitch); i <= (rx + 469) / pitch; i++)
        for (let j = -Math.floor((rz + 469) / pitch); j <= (rz + 469) / pitch; j++) {
            const x = i * pitch + far() * 8 - 4,
                z = j * pitch + far() * 8 - 4
            const depth = Math.max(Math.abs(x) - rx, Math.abs(z) - rz)
            if (depth < 148 || far() < 0.16) continue
            const w = 16 + far() * 12,
                d = 15 + far() * 13
            if (protectedFrontage(corridors, x, z, w, d, 0)) continue
            const h = 14 + Math.floor(far() ** 2 * (depth > 245 ? 24 : 12)) * 3.4
            add(batches.skyline, palette[Math.floor(far() * palette.length)], x, z, h / 2, w, d, h)
        }
    const packed = Object.fromEntries(
        Object.entries(batches).map(([key, batch]) => [key, pack(batch)]),
    ) as Record<keyof typeof batches, ReturnType<typeof pack>>
    return { batches: packed, site, trees: trees.map(pack) }
}

export function pack(batch: Batch) {
    const matrices = new Float32Array(batch.length * 16)
    const colors = new Float32Array(batch.length * 3)
    const tint = new Color()
    batch.forEach(({ matrix, color }, index) => {
        matrix.toArray(matrices, index * 16)
        tint.set(color).toArray(colors, index * 3)
    })
    return { length: batch.length, matrices, colors }
}
