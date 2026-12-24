import { arrowOutline } from './arrows'
import { junctionPatches } from './junctions'
import { Color, ShapeUtils, Vector2, Vector3 } from 'three'
import type { NetworkView, PavementMark, RoadSurface, RoadMarking, Vec3 } from '@/generated'
import { toThree } from '@/lib/coords'

const asphalt = '#464e59',
    shoulder = '#76818a',
    concrete = '#b4b9b7'
export const curbHeight = 0.13
const paint = '#d0d6dc',
    yellow = '#ffc146'
const materials: Record<string, string> = {
    sidewalk: concrete,
    shoulder,
    border: shoulder,
    biking: asphalt,
    bicycle: asphalt,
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
    driving(s: RoadSurface, stops: PavementMark[]) {
        const { inner_boundary: a, outer_boundary: b } = s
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
    walk(a: Vec3[], b: Vec3[]) {
        // Interpolate metre coordinates along both edges of each quad. The
        // same station on either side makes the joints normal to curved walks.
        while (this.paving.length < this.positions.length) this.paving.push(0, 0, 0)
        let station = 0
        const width = (i: number) => Math.hypot(b[i].x - a[i].x, b[i].y - a[i].y)
        const length = (p: Vec3, q: Vec3) => Math.hypot(p.x - q.x, p.y - q.y, p.z - q.z)
        for (let i = 1; i < Math.min(a.length, b.length); i++) {
            const next = station + (length(a[i - 1], a[i]) + length(b[i - 1], b[i])) / 2
            const u = width(i - 1),
                v = width(i)
            this.paving.push(
                station,
                0,
                u,
                next,
                0,
                v,
                station,
                u,
                u,
                station,
                u,
                u,
                next,
                0,
                v,
                next,
                v,
                v,
            )
            station = next
        }
        this.strip(a, b, concrete, curbHeight)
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
                const heading = Math.atan2(p.z - q.z, q.x - p.x) + (s.key.lane_id > 0 ? Math.PI : 0)
                const stroke = (...line: number[][]) =>
                    this.stripe(
                        line.map(([x, y]) => offset({ x: c.x, y: -c.z, z: c.y }, heading, x, y)),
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
    ) {
        if (line.length < 2 || on <= 0) return
        const [a, b] = edges(line, width, shift)
        let station = 0
        for (let i = 1; i < line.length; i++) {
            const p = line[i - 1],
                q = line[i]
            const length = Math.hypot(q.x - p.x, q.y - p.y, q.z - p.z)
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
    marking(m: RoadMarking) {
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
                    l.t_offset,
                    l.explicit,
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
                    (i - (kinds.length - 1) / 2) * Math.max(.32,m.width+.12),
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

export function surfaces(view: NetworkView, center: Vector3) {
    const ground = new Batch(center),
        markings = new Batch(center, true)
    const stops = view.pavement_marks.filter((m) => m.kind === 'stop_line')
    const paths = view.road_surfaces.filter((s) => s.kind === 'sidewalk' && !s.key.opposite)
    for (const s of view.road_surfaces) {
        if (s.key.opposite || s.kind === 'sidewalk') continue
        if (s.kind === 'biking' || s.kind === 'bicycle') {
            // Junction connectors share the asphalt patch with all other movements.
            if (s.is_junction_lane) continue
            markings.cycleSymbols(s)
        }
        if (s.kind === 'driving' && !s.is_junction_lane) ground.driving(s, stops)
        else ground.strip(s.inner_boundary, s.outer_boundary, materials[s.kind] ?? asphalt)
    }
    // Use exact varying boundaries where available. Standalone walking paths only supply a centre and width.
    for (const s of paths)
        if (s.inner_boundary.length && s.outer_boundary.length)
            ground.walk(s.inner_boundary, s.outer_boundary)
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
                Math.hypot((a[j].x + b[j].x) / 2 - t.x, (a[j].y + b[j].y) / 2 - t.y) < 0.2
            return (near(p, 0) && near(q, a.length - 1)) || (near(q, 0) && near(p, a.length - 1))
        })
        if (!matches) ground.walk(...edges(line, view.sidewalk_widths[i] ?? 1.8))
    })
    for (const patch of junctionPatches(view.road_surfaces)) ground.polygon(patch, asphalt)
    for (const corners of Object.values(view.junction_corners ?? {})) {
        ground.polygon(
            corners.flatMap((c) => c.edge),
            asphalt,
        )
        for (const c of corners) {
            ground.strip(c.edge, c.shoulder, shoulder)
            if (c.edge_line) markings.stripe(c.edge, c.edge_line, paint)
        }
    }
    for (const m of view.road_markings) markings.marking(m)
    for (const m of view.pavement_marks) markings.symbol(m)
    return [ground.arrays(), markings.arrays()]
}
