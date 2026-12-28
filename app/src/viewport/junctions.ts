import ClipperLib from 'clipper-lib'
import type { RoadSurface, Vec3 } from '@/generated'

const { Clipper, PolyType, ClipType, PolyFillType, PolyTree } = ClipperLib
const scale = 1000

// At flat urban junctions the outside sidewalk corners delimit a single
// paved surface. Lane ribbons alone omit the inside of wide cycle turns
// and the spaces between protected turning movements. Join only matching
// cross sections, leaving islands, rings and partial imports to clipping.
export function kerbOutline(corners: Vec3[][]) {
    if (corners.length < 3 || corners.length > 8 || corners.some((c) => c.length < 2)) return null
    const origin = corners[0][0]
    const used = new Set<Vec3[]>()
    const ring: Vec3[] = []
    let side = corners[0]
    while (!used.has(side)) {
        used.add(side)
        ring.push(...side)
        const a = side[side.length - 2],
            b = side[side.length - 1]
        const length = Math.hypot(b.x - a.x, b.y - a.y)
        if (length < 1e-5) return null
        const dx = (b.x - a.x) / length,
            dy = (b.y - a.y) / length
        const matches = corners.filter((next) => {
            if (side === next) return false
            const [c, d] = next
            const x = c.x - b.x,
                y = c.y - b.y
            // A return turns right, with pavement to its left. Across
            // the road its other curb points in the opposite direction.
            const width = y * dx - x * dy
            return (
                width > 1 &&
                Math.abs(x * dx + y * dy) < 0.3 + width * 0.065 &&
                (d.x - c.x) * dx + (d.y - c.y) * dy < -0.97 * Math.hypot(d.x - c.x, d.y - c.y)
            )
        })
        if (matches.length !== 1) return null
        side = matches[0]
    }
    if (side !== corners[0] || used.size !== corners.length) return null
    if (ring.some((p) => Math.abs(p.z - origin.z) > 0.01)) return null
    return ring
}

// Each movement describes a swept ribbon. At a shared splitter tip two ribbons
// can touch in just one vertex, enclosing an unmodelled piece of pavement.
export function junctionPatches(surfaces: RoadSurface[]) {
    const groups = new Map<number, RoadSurface[]>()
    const corners = new Map<number, Vec3[][]>()
    for (const s of surfaces) {
        if (!s.is_junction_lane || s.junction_id === null || s.key.opposite) continue
        if (s.kind === 'sidewalk') {
            const paths = corners.get(s.junction_id) ?? []
            paths.push(s.inner_boundary)
            corners.set(s.junction_id, paths)
            continue
        }
        if (!['driving', 'restricted', 'taper', 'biking', 'bicycle'].includes(s.kind)) continue
        const group = groups.get(s.junction_id) ?? []
        group.push(s)
        groups.set(s.junction_id, group)
    }
    const patches: Vec3[][] = []
    for (const [id, group] of groups) {
        const boundary = kerbOutline(corners.get(id) ?? [])
        if (
            boundary &&
            group.every((s) => s.inner_boundary.every((p) => Math.abs(p.z - boundary[0].z) < 0.02))
        ) {
            patches.push(boundary)
            continue
        }
        const clip = new Clipper()
        clip.StrictlySimple = true
        const points: Vec3[] = []
        for (const s of group) {
            const ring = [...s.inner_boundary, ...s.outer_boundary.slice().reverse()]
            points.push(...ring)
            const path = ring.map((p) => ({
                X: Math.round(p.x * scale),
                Y: Math.round(p.y * scale),
            }))
            if (!Clipper.Orientation(path)) path.reverse()
            clip.AddPath(path, PolyType.ptSubject, true)
        }
        const union = new PolyTree()
        clip.Execute(ClipType.ctUnion, union, PolyFillType.pftNonZero, PolyFillType.pftNonZero)
        for (const outline of union.Childs()) {
            for (const gap of outline.Childs()) {
                const contour = gap.Contour()
                // Keep substantial islands and the centre of circular roads open.
                if (Math.abs(Clipper.Area(contour)) > 12 * scale * scale) continue
                // Overlap the neighbouring ribbons by 1 cm. Their original vertices
                // are unquantised, so touching the clipped edge alone can leave
                // hairline cracks at subpixel sample positions during panning.
                const offset = new ClipperLib.ClipperOffset()
                offset.AddPath(
                    contour,
                    ClipperLib.JoinType.jtSquare,
                    ClipperLib.EndType.etClosedPolygon,
                )
                const widened: ClipperLib.Paths = []
                offset.Execute(widened, 0.01 * scale)
                for (const path of widened) {
                    const ring = path.map(({ X, Y }) => {
                        const x = X / scale,
                            y = Y / scale
                        let best = Infinity,
                            z = 0
                        for (const p of points) {
                            const d = (x - p.x) ** 2 + (y - p.y) ** 2
                            if (d < best) {
                                best = d
                                z = p.z
                            }
                        }
                        return { x, y, z }
                    })
                    if (ring.every((p) => Math.abs(p.z - ring[0].z) < 0.4)) patches.push(ring)
                }
            }
        }
    }
    return patches
}
