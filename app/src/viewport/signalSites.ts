import { Line3, Triangle, Vector3 } from 'three'
import type { NetworkView } from '@/generated'
import { toThree } from '@/lib/coords'
import { curbHeight } from './surfaces'

// Expand each bound by the query radius once. A point then needs a single
// cell lookup. Insertion order is preserved for equally good curb candidates.
function nearby<T>(
    items: T[],
    radius: number,
    ends: (item: T) => [Vector3, Vector3],
): (p: Vector3) => T[] {
    const bins = new Map<string, T[]>()
    const cell = (v: number) => Math.floor(v / 24)
    for (const item of items) {
        const [a, b] = ends(item)
        const x0 = cell(Math.min(a.x, b.x) - radius)
        const z0 = cell(Math.min(a.z, b.z) - radius)
        const x1 = cell(Math.max(a.x, b.x) + radius)
        const z1 = cell(Math.max(a.z, b.z) + radius)
        // Keep the original scan for extreme imported coordinates or unsampled spans.
        if (![x0, z0, x1, z1].every(Number.isSafeInteger) || (x1-x0+1)*(z1-z0+1) > 256)
            return () => items
        for (let x = x0; x <= x1; x++) {
            for (let z = z0; z <= z1; z++) {
                const key = x + ',' + z
                let bucket = bins.get(key)
                if (!bucket) bins.set(key, (bucket = []))
                bucket.push(item)
            }
        }
    }
    return (p) => bins.get(cell(p.x) + ',' + cell(p.z)) ?? []
}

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
                // Put a pole at the back of a narrow walk, leaving the
                // central walking line open even on a 1.5 m ramp.
                const width = v.length()
                const inset = sidewalk && width < 2.25 ? Math.max(0.47, width - 0.16) : 0.55
                return (sidewalk ? p : outer[i]).clone().add(v.setLength(inset))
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
    const curbCandidates = nearby(edges, 12, ({ line }) => [line.start, line.end])
    const laneCandidates = nearby(lanes, 0.46, ({ low, high }) => [low, high])
    // The compiler places the main gantries before roadside signs.
    // Reserve the same bases while fitting additional scene furniture.
    const occupied: Vector3[] = []
    for (const { mast } of view.signals) {
        if (mast?.suspension === 0) occupied.push(toThree(mast.position).sub(center))
        if (mast?.repeater) occupied.push(toThree(mast.repeater).sub(center))
    }
    const nearest = new Vector3()
    function clear(p: Vector3, margin = 0.46) {
        if (occupied.some((q) => q.distanceToSquared(p) < 0.64)) return false
        for (const { low, high, first, second } of laneCandidates(p)) {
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
                if (Math.hypot(nearest.x - p.x, nearest.z - p.z) < margin) return false
            }
        }
        return true
    }
    return (target: Vector3, options: { heading?: number; placement?: 'curb' | 'sign' } = {}) => {
        const { heading, placement } = options
        const sites: { p: Vector3; score: number; sidewalk: boolean }[] = []
        for (const { line, sidewalk } of curbCandidates(target)) {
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
                sites.push({ p, score, sidewalk })
            }
        }
        const site = sites.sort((a, b) => a.score - b.score).find((o) => clear(o.p))
        if (!site) {
            // A sign with a 91 mm shaft fits at an explicit position on
            // a narrow splitter. Do not relax the clearance for signals
            // or generate these positions from the driving lane edges.
            if (heading !== undefined || placement === 'curb') return
            if (!clear(target, placement === 'sign' ? 0.38 : 0.46)) return
            occupied.push(target)
            return target
        }
        if (site.sidewalk) site.p.y += curbHeight
        occupied.push(site.p)
        return site.p
    }
}

type Point = NetworkView['junction_centers'][number]
type Fixture = { p: Vector3; id?: number; s: NetworkView['signals'][number] }

/** The signal's lane_indices include all bound traffic. Its approach_lanes
 * contain motor heads only. Match the additional signed cycle strip on
 * the same approach rather than shadowing lights from the opposite curb. */
export function cycleHeads(view: NetworkView) {
    type Key = NetworkView['road_surfaces'][number]['key']
    const strips = new Map<string,Key>()
    const side = (k: Key) => JSON.stringify([k.road_id,k.section_index,Math.sign(k.lane_id)])
    for (const r of view.road_surfaces) {
        if (!r.is_junction_lane && (r.kind==='biking'||r.kind==='bicycle')) strips.set(side(r.key),r.key)
    }
    return (s: Fixture['s']) => {
        const lanes=s.approach_lanes
        if(!s.dynamic || !lanes?.length || s.lane_indices.length <= lanes.length)return
        return strips.get(side(lanes[0].key))
    }
}

export type SignalStyle = {
    countdowns?: boolean
    towers?: [number, number][]
    country?: string
    /** Optional complete PNG sign faces by kind, or speed_limit:<km/h>. */
    prints?: Record<string, string>
    /** Intersection centre, deck heading and underside elevation in map coordinates. */
    underpasses?: [number, number, number, number][]
}

type Support = { site: Vector3; suspension: number; repeater?: Vector3 }

/** Find a support before positioning the lights. A T has no parallel
 * receiving curb. A skew crossing under a bridge can suspend the beam
 * from the deck instead of obstructing the first pedestrian island. */
export function mastSite(
    f: Fixture,
    junction: Point | undefined,
    fixtures: Fixture[],
    mount: ReturnType<typeof poleSites>,
    style?: SignalStyle,
): Support | undefined {
    const { s, id, p } = f
    if (!junction || (s.approach_lanes?.length ?? 0) < 2 || s.z_offset > 0) return
    const a = Math.cos(s.heading), b = Math.sin(s.heading)
    const reach = (junction.x - s.position.x) * a + (junction.y - s.position.y) * b
    if (reach < 3 || reach > 80) return
    const support = Array.isArray(style?.underpasses) && style.underpasses.find((r) =>
        Array.isArray(r) && r.length === 4 && r.every(Number.isFinite) &&
        Math.hypot(r[0]-junction.x, r[1]-junction.y) < 8 &&
        Math.abs(Math.sin(r[2] - s.heading)) > 0.85 && r[3] - junction.z > 7.8,
    )
    const at = (distance: number, y = p.y) => new Vector3(p.x+distance*a,y,p.z-distance*b)
    if (s.mast) {
        const { position, suspension, repeater } = s.mast
        const local = (v: Point) => p.clone().add(new Vector3(
            v.x - s.position.x,
            v.z - (s.position.z - s.z_offset),
            s.position.y - v.y,
        ))
        return {
            site: local(position),
            suspension: support && suspension ? support[3] - position.z : suspension,
            repeater: repeater && local(repeater),
        }
    }
    if (support) {
        return { site: at(reach), suspension: support[3] - (s.position.z - s.z_offset) }
    }
    const opposing = fixtures.find((o) =>
        o.id === id && o.s.dynamic && Math.cos(o.s.heading - s.heading) < -0.94,
    )
    const span = opposing ? (opposing.p.x-p.x)*a - (opposing.p.z-p.z)*b : 2*reach
    const far = Math.max(reach, span-4.9)
    const target = at(far, opposing?.p.y)
    let site = mount(target, { heading: s.heading })
    if (!site && style?.country === 'CN') {
        // On a terminating approach the sidewalk across the intersection
        // runs transversely. Only accept a real curb, never a free point
        // in an unmeshed portion of the intersection.
        site = mount(target, { placement: 'curb' })
        if (!site) site = mount(at(reach + 0.55*(far-reach)), { placement: 'curb' })
    }
    if (site) return { site, suspension: 0 }
}
