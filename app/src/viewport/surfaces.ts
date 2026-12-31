import { arrowOutline } from './arrows'
import { junctionPatches } from './junctions'
import { Color, ShapeUtils, Vector2, Vector3 } from 'three'
import type { NetworkView, PavementMark, RoadSurface, RoadMarking, Vec3 } from '@/generated'
import { toThree } from '@/lib/coords'

const asphalt = '#464e59',
    concrete = '#b4b9b7'
export const curbHeight = 0.13
const paint = '#d0d6dc',
    yellow = '#ffc146'
const materials: Record<string, string> = {
    sidewalk: concrete,
    // A change in permitted traffic does not imply a paving seam.
    // Keep the asphalt scan continuous under edge lines and separators.
    shoulder: asphalt,
    border: asphalt,
    median: '#889b75',
    restricted: asphalt,
    parking: '#59646f',
    grass: '#839c76',
}
export function offset(p: Vec3, heading: number, along: number, across: number, lift = 0): Vec3 {
    const c = Math.cos(heading),
        s = Math.sin(heading)
    return { x: p.x + along * c - across * s, y: p.y + along * s + across * c, z: p.z + lift }
}
export function edges(line: Vec3[], width: number, shift = 0) {
    const a: Vec3[] = [],
        b: Vec3[] = []
    line.forEach((p, i) => {
        const l = line[i - 1] ?? p,
            r = line[i + 1] ?? p
        const angle = Math.atan2(r.y - l.y, r.x - l.x)
        a.push(offset(p, angle, 0, shift - width / 2))
        b.push(offset(p, angle, 0, shift + width / 2))
    })
    return [a, b] as const
}

// Collapse repeated translations after computing both edges. This retains
// the normals on either side of a corner and every change of grade, bank or
// width. Keep short triangles near the camera for depth precision.
export function compactStrip(
    a: Vec3[], b: Vec3[], axis = a, roadS?: number[],
): [Vec3[], Vec3[], Vec3[], number[]?] {
    if (roadS?.length !== axis.length) roadS = undefined
    if (a.length < 3 || b.length !== a.length || axis.length !== a.length) return [a, b, axis, roadS]
    const kept = [0]
    let start = 0
    let dx = 0, dy = 0, dz = 0
    const matches = (p: Vec3, q: Vec3) =>
        Math.abs(q.x - p.x - dx) < 1e-8 &&
        Math.abs(q.y - p.y - dy) < 1e-8 &&
        Math.abs(q.z - p.z - dz) < 1e-8
    for (let i = 1; i + 1 < a.length; i++) {
        if (start === i - 1) {
            dx = a[i].x - a[start].x
            dy = a[i].y - a[start].y
            dz = a[i].z - a[start].z
        }
        const span = i + 1 - start
        if (
            span <= 32 &&
            (!roadS || Math.abs(roadS[i + 1] + roadS[i - 1] - 2 * roadS[i]) < 1e-8) &&
            span * span * (dx * dx + dy * dy + dz * dz) <= 16 * 16 &&
            matches(a[i], a[i + 1]) &&
            matches(b[i - 1], b[i]) && matches(b[i], b[i + 1]) &&
            (axis === a || (matches(axis[i - 1], axis[i]) && matches(axis[i], axis[i + 1])))
        ) continue
        kept.push(i)
        start = i
    }
    kept.push(a.length - 1)
    if (kept.length === a.length) return [a, b, axis, roadS]
    const left = kept.map(i => a[i])
    return [left, kept.map(i => b[i]), axis === a ? left : kept.map(i => axis[i]), roadS && kept.map(i => roadS[i])]
}

// Bake independent triangles in one local coordinate system. Sharp curb edges keep flat normals.
class Batch {
    positions: number[] = []
    colors: number[] = []
    widths: number[] = []
    paving: number[] = []
    private vertex = new Vector3()
    private tint = new Color()
    constructor(
        private center: Vector3,
        private isPaint = false,
    ) {}
    triangle(a: Vec3, b: Vec3, c: Vec3, color: string, height = 0) {
        this.tint.set(color)
        for (const p of [a, b, c]) {
            const v = toThree(p, this.vertex).sub(this.center)
            this.positions.push(v.x, v.y + height, v.z)
            this.colors.push(this.tint.r, this.tint.g, this.tint.b)
            if (this.isPaint) this.widths.push(0, 0)
        }
    }
    polygon(points: Vec3[], color: string) {
        const outline = points.map((p) => new Vector2(p.x, p.y))
        for (const [i, j, k] of ShapeUtils.triangulateShape(outline, []))
            this.triangle(points[i], points[j], points[k], color)
    }
    strip(a: Vec3[], b: Vec3[], color: string, height = 0) {
        for (let i = 1; i < Math.min(a.length, b.length); i++) {
            this.triangle(a[i - 1], a[i], b[i - 1], color, height)
            this.triangle(b[i - 1], a[i], b[i], color, height)
        }
    }
    cycleEdge(s: RoadSurface) {
        const [a, b] = compactStrip(s.inner_boundary, s.outer_boundary)
        if (a.length !== b.length) return this.strip(a, b, asphalt)
        // The concrete gutter occupies the outside of the paved strip.
        // Share vertices at the joint and let it taper away at a lane tip.
        const seam = b.map((p, i) => {
            const x = a[i].x - p.x, y = a[i].y - p.y
            const t = Math.min(0.18, 0.26 / Math.max(0.01, Math.hypot(x, y)))
            return { x: p.x + x * t, y: p.y + y * t, z: p.z + (a[i].z - p.z) * t }
        })
        this.strip(a, seam, asphalt)
        this.strip(seam, b, '#747d82')
    }
    driving(s: RoadSurface, stops: PavementMark[]) {
        const [a, b] = compactStrip(s.inner_boundary, s.outer_boundary)
        if (!a.length || !b.length) return
        if (a.length !== b.length) return this.strip(a, b, asphalt)
        const end = s.key.lane_id < 0 ? a.length - 1 : 0
        const stop = stops.find((m) => {
            const x = (a[end].x + b[end].x) * 0.5 - m.center.x,
                y = (a[end].y + b[end].y) * 0.5 - m.center.y
            const cos = Math.cos(m.heading),
                sin = Math.sin(m.heading)
            return Math.abs(x * cos + y * sin) < m.length / 2 && Math.abs(y * cos - x * sin) < 16
        })
        const start = this.positions.length / 3
        this.strip(a, b, asphalt)
        while (this.widths.length < start * 2) this.widths.push(20, 100)
        const sides = a.map((p, i) => Math.hypot(p.x - b[i].x, p.y - b[i].y) * 0.5)
        const distances = a.map((p, i) =>
            stop
                ? Math.abs(
                      ((p.x + b[i].x) * 0.5 - stop.center.x) * Math.sin(stop.heading) -
                          ((p.y + b[i].y) * 0.5 - stop.center.y) * Math.cos(stop.heading),
                  )
                : 100,
        )
        for (let i = 1; i < a.length; i++) {
            const l = sides[i - 1],
                r = sides[i],
                d = distances[i - 1],
                e = distances[i]
            this.widths.push(-l, d, -r, e, l, d, l, d, -r, e, r, e)
        }
    }
    walk(inner: Vec3[], outer: Vec3[]) {
        const [a, b] = compactStrip(inner, outer)
        if (a.length < 2 || a.length !== b.length) return
        // One continuous cross section, not a second coplanar decal. Keep
        // texture station and distance from the kerb continuous across the
        // 12 mm raised guide and its bevels, even through changes of grade.
        while (this.paving.length < this.positions.length) this.paving.push(0, 0, 0)
        const length = (p: Vec3, q: Vec3) => Math.hypot(p.x - q.x, p.y - q.y, p.z - q.z)
        let station = 0
        const section = (i: number) => {
            const p = a[i], q = b[i]
            const w = Math.hypot(q.x - p.x, q.y - p.y)
            const height = 0.012 * Math.max(0, Math.min(1, (w - 1.46) / 0.03))
            const half = w / 2
            const inset = Math.min(0.17, half)
            const top = Math.min(0.15, half)
            const point = (across: number, rise = 0) => {
                const t = w > 0 ? across / w : 0
                const v = {
                    x: p.x + t * (q.x - p.x),
                    y: p.y + t * (q.y - p.y),
                    z: p.z + t * (q.z - p.z) + rise,
                }
                return { v, s: station, across, w }
            }
            return [
                point(0),
                point(half - inset),
                point(half - top, height),
                point(half + top, height),
                point(half + inset),
                point(w),
            ]
        }
        type Corner = ReturnType<typeof section>[number]
        const vertex = (p: Corner) => this.paving.push(p.s, p.across, p.w)
        const triangle = (x: Corner, y: Corner, z: Corner) => {
            this.triangle(x.v, y.v, z.v, concrete, curbHeight)
            vertex(x)
            vertex(y)
            vertex(z)
        }
        let prev = section(0)
        for (let i = 1; i < a.length; i++) {
            station += (length(a[i - 1], a[i]) + length(b[i - 1], b[i])) / 2
            const next = section(i)
            const step = Math.max(prev[0].w, next[0].w) <= 1.46 ? 5 : 1
            for (let k = 0; k < 5; k += step) {
                triangle(prev[k], next[k], prev[k + step])
                triangle(prev[k + step], next[k], next[k + step])
            }
            prev = next
        }
        for (const line of [a, b, [a[0], b[0]], [a[a.length - 1], b[b.length - 1]]]) {
            this.strip(
                line,
                line.map((p) => ({ ...p, z: p.z + curbHeight })),
                '#929ba2',
            )
        }
    }
    cycleSymbols(s: RoadSurface) {
        const a = s.inner_boundary,
            b = s.outer_boundary
        const mid = (i: number) => toThree(a[i]).lerp(toThree(b[i]), 0.5)
        let station = 0,
            next = 10
        for (let i = 1; i < a.length; i++) {
            const p = mid(i - 1),
                q = mid(i),
                len = p.distanceTo(q)
            while (len > 0 && next <= station + len && next < s.stations.at(-1)! - 5) {
                const c = p.clone().lerp(q, (next - station) / len)
                const reverse = s.key.lane_id > 0
                const heading = Math.atan2(p.z - q.z, q.x - p.x) + (reverse ? Math.PI : 0)
                const distance = Math.hypot(q.x - p.x, q.z - p.z)
                const slope = distance ? ((reverse ? -1 : 1) * (q.y - p.y)) / distance : 0
                const stroke = (...line: number[][]) =>
                    this.stripe(
                        line.map(([x, y]) =>
                            offset({ x: c.x, y: -c.z, z: c.y }, heading, x, y, slope * x),
                        ),
                        0.085,
                        paint,
                    )
                for (const x of [-0.51, 0.51])
                    stroke(
                        ...Array.from({ length: 25 }, (_, j) => [
                            x + 0.29 * Math.cos((j * Math.PI) / 12),
                            -0.18 + 0.29 * Math.sin((j * Math.PI) / 12),
                        ]),
                    )
                stroke([-0.51, -0.18], [-0.16, 0.22], [0.36, 0.22], [0, -0.18], [-0.51, -0.18])
                stroke([0, -0.18], [-0.23, 0.37])
                stroke([-0.34, 0.37], [-0.12, 0.37])
                stroke([0.51, -0.18], [0.29, 0.46], [0.51, 0.46])
                next += 32
            }
            station += len
        }
    }
    // Carry the pattern through sample boundaries, including bends and grade breaks.
    stripe(
        line: Vec3[],
        width: number,
        color: string,
        on = Infinity,
        off = 0,
        start = 0,
        shift = 0,
        once = false,
        reference?: number[],
    ) {
        if (line.length < 2 || on <= 0) return
        const [a, b, stations, roadS] = compactStrip(...edges(line, width, shift), line, reference)
        let station = 0
        for (let i = 1; i < stations.length; i++) {
            const p = stations[i - 1],
                q = stations[i]
            // A lane border on a curve can be substantially shorter than
            // the reference line. OpenDRIVE patterns are measured along s.
            const length = roadS
                ? roadS[i] - roadS[i - 1]
                : Math.hypot(q.x - p.x, q.y - p.y, q.z - p.z)
            if (length < 1e-6) continue
            const end = station + length
            const at = (side: Vec3[], s: number) => {
                const l = side[i - 1],
                    r = side[i],
                    t = (s - station) / length
                return {
                    x: l.x + (r.x - l.x) * t,
                    y: l.y + (r.y - l.y) * t,
                    z: l.z + (r.z - l.z) * t,
                }
            }
            while (start < end) {
                const from = Math.max(start, station),
                    to = Math.min(end, start + on)
                if (to > from) {
                    const l = at(a, from),
                        r = at(b, from),
                        l2 = at(a, to),
                        r2 = at(b, to)
                    this.strip([l, l2], [r, r2], color)
                    // Map paint can grow to a pixel without changing the physical geometry.
                    if (width < 0.45) {
                        const x = (l.x - r.x) / 2,
                            y = (r.y - l.y) / 2,
                            u = (l2.x - r2.x) / 2,
                            v = (r2.y - l2.y) / 2
                        this.widths.splice(-12, 12, x, y, u, v, -x, -y, -x, -y, u, v, -u, -v)
                    }
                }
                if (start + on >= end) break
                if (once) return
                start += on + Math.max(0, off)
            }
            station = end
        }
    }
    marking(m: RoadMarking, inset = 0) {
        const color = m.color === 'yellow' ? yellow : paint
        if (m.lines.length) {
            for (const l of m.lines)
                this.stripe(
                    m.polyline,
                    l.width || m.width || 0.15,
                    l.color === 'yellow' ? yellow : l.color === 'white' ? paint : color,
                    l.length || Infinity,
                    l.space,
                    l.s_offset,
                    l.t_offset + inset,
                    l.explicit,
                    m.stations,
                )
        } else {
            const kinds = m.kind.split(' ')
            kinds.forEach((kind, i) => {
                if (kind === 'none') return
                // Default dashes touch both clipped boundaries. Explicit XODR patterns above
                // keep their authored stations and spacing, including partial first/last dashes.
                const length = m.polyline.reduce(
                    (sum, p, i, line) =>
                        i
                            ? sum +
                              Math.hypot(
                                  p.x - line[i - 1].x,
                                  p.y - line[i - 1].y,
                                  p.z - line[i - 1].z,
                              )
                            : 0,
                    0,
                )
                const intervals = Math.max(1, Math.round((length - 2) / 6))
                const dash = Math.min(2, length / (intervals * 2 + 1))
                this.stripe(
                    m.polyline,
                    m.width || 0.15,
                    color,
                    kind === 'broken' ? dash : Infinity,
                    (length - dash) / intervals - dash,
                    0,
                    inset + (i - (kinds.length - 1) / 2) * Math.max(.32,m.width+.12),
                )
            })
        }
    }
    symbol(m: PavementMark) {
        if (m.contours?.length) {
            for (const ring of m.contours) this.polygon(ring, paint)
            return
        }
        const point = (x: number, y: number) =>
            offset(m.center, m.heading, x * m.length, y * m.width)
        if (m.kind.startsWith('arrow') && m.width > 0 && m.length > 0) {
            this.polygon(
                arrowOutline(m.kind).map(({ x, y }) =>
                    offset(m.center, m.heading, (x * m.length) / 3, (y * m.length) / 3, x*m.length*m.grade/3),
                ),
                paint,
            )
        } else if (m.kind === 'stop_line' || m.kind === 'yield_line') {
            this.stripe(
                [point(-0.5, 0), point(0.5, 0)],
                m.width,
                paint,
                m.kind === 'yield_line' ? 0.6 : Infinity,
                0.35,
            )
        }
    }
    arrays() {
        while (!this.isPaint && this.widths.length < (this.positions.length / 3) * 2)
            this.widths.push(20, 100)
        if (!this.isPaint)
            while (this.paving.length < this.positions.length) this.paving.push(0, 0, 0)
        return {
            paving: new Float32Array(this.paving),
            positions: new Float32Array(this.positions),
            colors: new Float32Array(this.colors),
            widths: new Float32Array(this.widths),
        }
    }
}

export function sidewalkStrips(view: NetworkView, visit: (a: Vec3[], b: Vec3[]) => void) {
    const paths = view.road_surfaces.filter((s) => s.kind === 'sidewalk' && !s.key.opposite)
    // Use exact varying boundaries where available. Standalone walking paths only supply a centre and width.
    for (const s of paths)
        if (s.inner_boundary.length && s.outer_boundary.length)
            visit(s.inner_boundary, s.outer_boundary)
    view.sidewalks.forEach((line, i) => {
        if (line.length < 2) return
        const p = line[0],
            q = line[line.length - 1]
        const matches = paths.some((s) => {
            const a = s.inner_boundary,
                b = s.outer_boundary
            const near = (t: Vec3, j: number) =>
                a[j] &&
                b[j] &&
                Math.hypot(
                    (a[j].x + b[j].x) / 2 - t.x,
                    (a[j].y + b[j].y) / 2 - t.y,
                    (a[j].z + b[j].z) / 2 - t.z,
                ) < 0.2
            return (near(p, 0) && near(q, a.length - 1)) || (near(q, 0) && near(p, a.length - 1))
        })
        if (!matches) visit(...edges(line, view.sidewalk_widths[i] ?? 1.8))
    })
}

export function surfaces(view: NetworkView, center: Vector3) {
    const ground = new Batch(center),
        markings = new Batch(center, true)
    const stops = view.pavement_marks.filter((m) => m.kind === 'stop_line')
    const cycleCrossings = new Set<string>()
    const laneKey = (k: RoadSurface['key']) => JSON.stringify([k.road_id, k.section_index, k.lane_id])
    for (const s of view.road_surfaces) {
        if (s.key.opposite || s.kind === 'sidewalk') continue
        if (s.kind === 'biking' || s.kind === 'bicycle') {
            // The crossing itself must remain paved even when its symbols
            // end at the stop line, e.g. next to a right-turn slip lane.
            if (!s.is_junction_lane) {
                if (!s.cycle_shoulder) markings.cycleSymbols(s)
                ground.cycleEdge(s)
                continue
            }
            cycleCrossings.add(laneKey(s.key))
        }
        if (s.kind === 'driving' && !s.is_junction_lane) ground.driving(s, stops)
        else {
            const [a, b] = compactStrip(s.inner_boundary, s.outer_boundary)
            ground.strip(a, b, materials[s.kind] ?? asphalt)
        }
    }
    sidewalkStrips(view, (a, b) => ground.walk(a, b))
    for (const patch of junctionPatches(view.road_surfaces)) ground.polygon(patch, asphalt)
    for (const corners of Object.values(view.junction_corners ?? {})) {
        ground.polygon(
            corners.flatMap((c) => c.edge),
            asphalt,
        )
        for (const c of corners) {
            ground.strip(c.edge, c.shoulder, asphalt)
            if (c.edge_line) markings.stripe(c.edge, c.edge_line, paint)
        }
    }
    for (const { junction_id, perimeter, planting } of view.corner_plantings ?? []) {
        const rim = [...perimeter, perimeter[0]]
        // Channel islands have a 30 cm apron outside their counterclockwise kerb.
        if (planting.length && view.junction_islands?.[junction_id]) {
            markings.stripe(rim, 0.15, paint, Infinity, 0, 0, -0.16)
        }
        const top = rim.map((p) => ({ ...p, z: p.z + 0.16 }))
        ground.strip(rim, top, concrete)
        ground.polygon(top.slice(0, -1), concrete)
        if (planting.length) ground.polygon(planting.map((p) => ({ ...p, z: p.z + 0.17 })), materials.grass)
    }
    for (const [id, radius] of Object.entries(view.junction_islands ?? {})) {
        const origin = view.junction_centers[Number(id)]
        const ring = (r: number, z: number) =>
            Array.from({ length: 81 }, (_, i) => offset(origin, i * Math.PI / 40, r, 0, z))
        ground.strip(ring(radius, 0), ring(radius, 0.14), concrete)
        ground.strip(ring(radius, 0.14), ring(radius - 0.22, 0.14), concrete)
        ground.polygon(ring(radius - 0.22, 0.14).slice(0, -1), materials.grass)
    }
    for (const m of view.road_markings) {
        // Keep an implicit crossing guide on its own asphalt, including at
        // raised kerbs. Explicit OpenDRIVE line offsets always win.
        const inside = m.kind === 'broken' && m.key && cycleCrossings.has(laneKey(m.key)) &&
            m.lines.every((l) => !l.explicit && l.t_offset === 0)
        markings.marking(m, inside ? -Math.sign(m.key.lane_id) * (m.width || 0.15) * 0.55 : 0)
    }
    for (const m of view.pavement_marks) markings.symbol(m)
    return [ground.arrays(), markings.arrays()]
}
