import { Line3, Triangle, Vector3 } from 'three'
import type { NetworkView } from '@/generated'
import { toThree } from '@/lib/coords'
import { curbHeight } from './surfaces'

// Work in the same local XZ plane as the road mesh. The approach marker describes
// a sight line, not the cross section on the opposite side of the junction.
export function poleSites(view: NetworkView, center: Vector3) {
    const edges: { line: Line3; sidewalk: boolean }[] = []
    const lanes: { first: Triangle; second: Triangle; low: Vector3; high: Vector3 }[] = []
    for (const s of view.road_surfaces) {
        const sidewalk = s.kind === 'sidewalk'
        if (
            s.key.opposite ||
            (!sidewalk && !['driving', 'biking', 'bicycle', 'taper'].includes(s.kind))
        )
            continue
        const inner = s.inner_boundary.map((p) => toThree(p).sub(center))
        const outer = s.outer_boundary.map((p) => toThree(p).sub(center))
        if (sidewalk || !s.is_junction_lane) {
            const strip = inner.map((p, i) => {
                const v = outer[i].clone().sub(p)
                return (sidewalk ? p : outer[i]).clone().add(v.setLength(0.55))
            })
            for (let i = 1; i < strip.length; i++)
                edges.push({ line: new Line3(strip[i - 1], strip[i]), sidewalk })
        }
        if (sidewalk) continue
        for (let i = 1; i < inner.length; i++) {
            const a = inner[i - 1],
                b = outer[i - 1],
                c = inner[i],
                d = outer[i]
            const low = a.clone().min(b).min(c).min(d),
                high = a.clone().max(b).max(c).max(d)
            lanes.push({ first: new Triangle(a, b, c), second: new Triangle(b, c, d), low, high })
        }
    }
    const occupied: Vector3[] = []
    const nearest = new Vector3()
    function clear(p: Vector3) {
        if (occupied.some((q) => q.distanceToSquared(p) < 0.64)) return false
        for (const { low, high, first, second } of lanes) {
            if (
                p.x < low.x - 0.46 ||
                p.x > high.x + 0.46 ||
                p.z < low.z - 0.46 ||
                p.z > high.z + 0.46 ||
                p.y < low.y - 2 ||
                p.y > high.y + 2
            )
                continue
            for (const face of [first, second]) {
                face.closestPointToPoint(p, nearest)
                if (Math.hypot(nearest.x - p.x, nearest.z - p.z) < 0.46) return false
            }
        }
        return true
    }
    return (target: Vector3, heading?: number) => {
        const options: { p: Vector3; score: number; sidewalk: boolean }[] = []
        for (const { line, sidewalk } of edges) {
            const length = line.distance()
            if (length < 0.001) continue
            const t = line.closestPointToPointParameter(target, true)
            line.at(t, nearest)
            if (nearest.distanceToSquared(target) > 144) continue
            // Reserve neighbouring curb positions for crosswalk poles and signs.
            for (const shift of [0, 0.95, -0.95]) {
                const along = t + shift / length
                if (along < 0 || along > 1) continue
                const p = line.at(along, new Vector3())
                const score = p.distanceToSquared(target) + (sidewalk ? 0 : 64)
                if (heading !== undefined) {
                    const dx = line.end.x - line.start.x,
                        dz = line.end.z - line.start.z
                    if (Math.abs(dx * Math.cos(heading) - dz * Math.sin(heading)) < 0.75 * length)
                        continue
                }
                options.push({ p, score, sidewalk })
            }
        }
        const site = options.sort((a, b) => a.score - b.score).find((o) => clear(o.p))
        if (!site) {
            // Imported signs may have a surveyed location with no adjacent sidewalk.
            if (heading !== undefined || !clear(target)) return
            occupied.push(target)
            return target
        }
        if (site.sidewalk) site.p.y += curbHeight
        occupied.push(site.p)
        return site.p
    }
}
