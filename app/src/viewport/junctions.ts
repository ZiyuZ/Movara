import ClipperLib from 'clipper-lib'
import type { RoadSurface, Vec3 } from '@/generated'

const { Clipper, PolyType, ClipType, PolyFillType, PolyTree } = ClipperLib
const scale = 1000
// Each movement describes a swept ribbon. At a shared splitter tip two ribbons
// can touch in just one vertex, enclosing an unmodelled piece of pavement.
export function junctionPatches(surfaces: RoadSurface[]) {
    const groups = new Map<number, RoadSurface[]>()
    for (const s of surfaces) {
        if (
            !s.is_junction_lane ||
            s.junction_id === null ||
            s.key.opposite ||
            !['driving', 'restricted', 'taper'].includes(s.kind)
        )
            continue
        const group = groups.get(s.junction_id) ?? []
        group.push(s)
        groups.set(s.junction_id, group)
    }
    const patches: Vec3[][] = []
    for (const group of groups.values()) {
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
