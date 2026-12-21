import { Object3D, Matrix4, Vector3 } from 'three'
import { streetTree, type TreeSpecimen } from './foliage'
import { toThree } from '@/lib/coords'
import type { Layers, MapProps } from './RoadNetworkMesh'
import type { SitePlan } from './streetscape'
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
    const site: SitePlan = { plots: [], beds: [], shadows: [], lamps: [] }
    const planting = sequence(817),
        details = sequence(320),
        architecture = sequence(8173)
    const batches: Record<
        'glass' | 'stone' | 'solid' | 'pole' | 'light' | 'leaf' | 'wood' | 'pot',
        Batch
    > = {
        glass: [],
        stone: [],
        solid: [],
        pole: [],
        light: [],
        leaf: [],
        wood: [],
        pot: [],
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
    const { glass, stone, solid, leaf, pole, wood, light, pot } = batches
    function building(x: number, z: number, a: number, distance: number) {
        const back = distance > 30
        const w = 12 + Math.floor(random() * 5) * 3,
            d = 12 + Math.floor(random() * 4) * 3
        if (!grid.reserve(x, z, w + 4, d + 4, a)) return
        // The facade axis shares a sample with a street tree or lamp.
        // Pass midway between two planting stations on the way out to the sidewalk.
        const walk = (spacing / 2) * (architecture() < 0.5 ? 1 : -1)
        const plaza = !back && architecture() < 0.51
        site.plots.push({ x, z, a, w: w + 1, d: d + 1, frontage: back ? 0 : distance, walk, plaza })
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
            // Individual recessed storefront bays, canopy and entrance frames.
            const trim = details() < 0.5 ? '#43515b' : '#675748'
            const canopy = details() < 0.4 ? '#58676b' : '#776453'
            const bays = w / 3
            for (let i = 0; i <= bays; i++)
                add(solid, trim, ...front(i * 3 - w / 2, 0.56), 1.7, 0.19, 0.19, 3.4, a)
            add(solid, trim, ...front(0, 0.59), 0.16, w + 1, 0.18, 0.32, a)
            add(solid, canopy, ...front(0, 1.07), 3.16, 5.8, 1.77, 0.28, a)
            add(solid, '#ced1c8', ...front(0, 1.08), 3, 5.46, 1.62, 0.06, a)
            add(solid, '#375364', ...front(0, 0.72), 1.45, 3.2, 0.16, 2.9, a)
            for (const side of [-1, 1])
                add(solid, '#c0bdaf', ...front(side * 0.22, 0.87), 1.12, 0.04, 0.08, 0.69, a)
            for (const u of [-1.55, 0, 1.55])
                add(solid, '#a1a9a6', ...front(u, 0.82), 1.46, 0.08, 0.09, 2.92, a)
            for (const side of [-1, 1]) {
                const [px, pz] = front(side * 3.54, 1.35)
                if (details() < 0.78) planter(px, pz, a)
            }
            if (details() < 0.78) {
                const side = -Math.sign(walk)
                const [bx, bz] = front(side * w * 0.3, 4.5)
                if (grid.reserve(bx, bz, 5.6, 2.2, a)) {
                    if (architecture() < 0.6) hedge(bx, bz, a, 4.8)
                    else bench(bx, bz, a)
                }
            }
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
    function bench(x: number, z: number, a: number) {
        const at = (u: number, t: number) =>
            [x + u * Math.cos(a) + t * Math.sin(a), z - u * Math.sin(a) + t * Math.cos(a)] as const
        const metal = '#424e53'
        for (const u of [-0.82, 0.82]) {
            add(solid, metal, ...at(u, 0), 0.2, 0.09, 0.49, 0.4, a)
            add(solid, metal, ...at(u, 0.25), 0.56, 0.08, 0.08, 0.68, a)
        }
        for (let j = 0; j < 4; j++)
            add(solid, '#ac7750', ...at(0, -0.225 + 0.14 * j), 0.44, 2.12, 0.12, 0.08, a)
        for (let j = 0; j < 3; j++)
            add(solid, '#b68055', ...at(0, 0.19), 0.6 + 0.125 * j, 2.12, 0.06, 0.105, a)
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
        const { shape, wood: bark, leaves } = species
        const spire = shape === 'spire',
            narrow = shape === 'column',
            hanging = shape === 'pendulous'
        const h = species.height * size * (0.95 + 0.14 * rnd()),
            radius = species.radius * size
        const phase = rnd() * Math.PI * 2
        const lean = radius * (spire ? 0.025 : 0.09 + 0.12 * rnd())
        const tip = new Vector3(
            x + Math.sin(phase) * lean,
            h * species.leader,
            z + Math.cos(phase) * lean,
        )
        const foot = new Vector3(x, 0, z)
        function limb(p: Vector3, q: Vector3, diameter: number) {
            const dx = q.x - p.x,
                dz = q.z - p.z
            add(
                wood,
                bark,
                (p.x + q.x) / 2,
                (p.z + q.z) / 2,
                (p.y + q.y) / 2,
                diameter,
                diameter,
                p.distanceTo(q),
                Math.atan2(-dz, dx),
                -Math.atan2(Math.hypot(dx, dz), q.y - p.y),
            )
        }
        limb(foot, tip, species.girth * size)
        const tint = rnd() < 0.5 ? 0 : 1
        const count = spire || narrow ? 6 : 5
        // Fork each scaffold into two smaller shoots. Keep all branches and
        // leaf sprays inside the same two instanced batches across species.
        for (let i = 0; i < count; i++) {
            const t = i / count,
                turn = phase + i * 2.4 + rnd() * 0.46
            const reach =
                radius * (0.6 + 0.29 * rnd()) * (spire ? 1 - t : narrow ? 0.84 - t * t : 1 - t ** 3)
            const level = h * (species.base + t * (0.96 - species.base))
            const branchDrop = spire ? 0.025 : narrow ? 0.15 : 0.19 + rnd() * 0.09
            const origin = foot
                .clone()
                .lerp(tip, Math.min(0.98, (level / h - branchDrop) / species.leader))
            const fork = new Vector3(
                origin.x + Math.cos(turn) * reach * 0.51,
                level - h * (spire ? 0.02 : 0.072),
                origin.z - Math.sin(turn) * reach * 0.51,
            )
            limb(origin, fork, (0.15 - 0.064 * t) * size)
            // Interior foliage bridges the space between sprays on adjacent limbs.
            const core = radius * (spire ? 1.47 - t * 0.88 : narrow ? 1.37 : 1.17)
            add(
                leaf,
                leaves[tint],
                fork.x,
                fork.z,
                level,
                core,
                core * 0.85,
                core * (narrow ? 1.68 : spire ? 1.07 : 0.96),
                turn,
                0.23 * Math.sin(turn),
            )
            for (const side of [-1, 1]) {
                const angle = turn + side * (0.34 + 0.48 * rnd())
                const reachTip = reach * (side === 1 ? 0.57 : 0.38)
                const end = new Vector3(
                    fork.x + Math.cos(angle) * reachTip,
                    level + h * (side === 1 ? rnd() * 0.05 : 0.07 + rnd() * 0.04),
                    fork.z - Math.sin(angle) * reachTip,
                )
                limb(fork, end, (0.075 - 0.024 * t) * size)
                const width = radius * (0.87 + 0.32 * rnd()) * (spire ? 1.1 - t * 0.68 : 1)
                const length =
                    width *
                    (narrow ? 1.78 : hanging ? 1.48 : spire ? 0.89 : shape === 'vase' ? 0.9 : 1)
                add(
                    leaf,
                    leafColor(t),
                    end.x,
                    end.z,
                    end.y - (hanging ? length * 0.24 : 0),
                    width,
                    width * 0.87,
                    length,
                    angle,
                    (rnd() - 0.5) * 0.52 + (hanging ? 0.26 : 0),
                )
            }
        }
        function leafColor(t: number) {
            return leaves[rnd() < 0.28 ? (t > 0.5 ? 2 : 0) : tint]
        }
        const length = planting() < 0.45 ? 5.3 : 2.6
        site.beds.push({ x, z, a, w: length, d: 2.1 })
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
    return { batches, site }
}
