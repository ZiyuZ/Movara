import type { Location, NetworkView, Vec3 } from '@/generated'

export function onPlaza(point?: Location | null) {
    return point?.key.road_id === 'plaza' && point.key.lane_id === 0
}

// The marker denotes the vehicle centre. Match the entrance and exit
// geometry used for pedestrian transfers by the simulation.
// The core validates lane access, the level and the full path to the door.
export function curbBay(view: NetworkView, gate: Location, door?: 'front' | 'middle') {
    if (!onPlaza(gate)) return
    const guide = view.plaza_walks?.[gate.key.section_index]
    if (!guide?.length) return
    const refuge = view.crosswalks?.some((c) => {
        if (c.owner !== 'refuge') return false
        const dx = Math.cos(c.heading) * c.length * 0.5
        const dy = Math.sin(c.heading) * c.length * 0.5
        return [guide[0], guide[guide.length - 1]].some(
            (tip) =>
                Math.abs(tip.z - c.center.z) <= 0.25 &&
                [-1, 1].some(
                    (side) =>
                        Math.hypot(
                            tip.x - c.center.x - side * dx,
                            tip.y - c.center.y - side * dy,
                        ) <= 1,
                ),
        )
    })
    if (door && refuge) return
    const back = door === 'front' ? -4.302 : door === 'middle' ? 0.662 : 1
    let z = 0
    let nearest = Infinity
    for (let i = 1; i < guide.length; i++) {
        const a = guide[i - 1],
            b = guide[i]
        const dx = b.x - a.x,
            dy = b.y - a.y
        const t = Math.min(
            1,
            Math.max(0, ((gate.x - a.x) * dx + (gate.y - a.y) * dy) / (dx * dx + dy * dy || 1)),
        )
        const distance = (gate.x - a.x - t * dx) ** 2 + (gate.y - a.y - t * dy) ** 2
        if (distance < nearest) {
            nearest = distance
            z = a.z + t * (b.z - a.z)
        }
    }
    const mid = (a: Vec3, b: Vec3) => ({
        x: (a.x + b.x) * 0.5,
        y: (a.y + b.y) * 0.5,
        z: (a.z + b.z) * 0.5,
    })
    let result: Location | undefined
    let score = Infinity
    for (const road of view.road_surfaces) {
        if (road.kind !== 'driving' || road.is_junction_lane) continue
        const { inner_boundary: inner, outer_boundary: outer, key } = road
        const step = key.lane_id < 0 ? 1 : -1
        let i = step < 0 ? inner.length - 1 : 0
        if (!inner.length) continue
        let a = mid(inner[i], outer[i])
        for (i += step; i >= 0 && i < inner.length; i += step) {
            const b = mid(inner[i], outer[i])
            const dx = b.x - a.x,
                dy = b.y - a.y
            const len = Math.sqrt(dx * dx + dy * dy)
            const ux = dx / len,
                uy = dy / len
            const from = (gate.x - a.x) * ux + (gate.y - a.y) * uy + back
            const right = (gate.x - a.x) * uy - (gate.y - a.y) * ux
            if (
                right >= (refuge ? 2.1 : 3.2) &&
                right <= 10 &&
                from >= -0.001 &&
                from <= len + 0.001 &&
                Math.abs(a.z + ((b.z - a.z) * from) / len - z) <= 0.25 &&
                right < score
            ) {
                result = { key, x: a.x + ux * from, y: a.y + uy * from }
                score = right
            }
            a = b
        }
    }
    return result
}
