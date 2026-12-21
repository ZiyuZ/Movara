import { Box3, Triangle, Vector3 } from 'three'
import type { RoadSurface } from '@/generated'
import { toThree } from '@/lib/coords'

export function roadSections(surfaces: RoadSurface[]) {
    const sections = new Map<string, RoadSurface[]>()
    for (const s of surfaces) {
        if (s.key.opposite || s.inner_boundary.length < 2 || s.outer_boundary.length < 2) continue
        const id = JSON.stringify([s.key.road_id, s.key.section_index])
        const group = sections.get(id)
        if (group) group.push(s)
        else sections.set(id, [s])
    }
    return [...sections.values()]
}

// Joined sections share lane endpoints, including the short connectors inside
// intersections. A lane drop alone does not make the whole cross section open.
export function openCorridors(sections: RoadSurface[][], center: Vector3) {
    const ends = sections.flatMap((section) => {
        const lanes = section.filter((s) => s.kind === 'driving')
        if (!lanes.length) return []
        return [0, -1].map((end) => ({
            section,
            end,
            lanes,
            points: lanes.map((lane) =>
                toThree(lane.inner_boundary.at(end)!).lerp(
                    toThree(lane.outer_boundary.at(end)!),
                    0.5,
                ),
            ),
        }))
    })
    const index = new Map<string, Set<(typeof ends)[number]>>()
    const key = (p: Vector3) => [p.x, p.y, p.z].map((n) => Math.round(n * 100)).join(',')
    for (const e of ends)
        for (const p of e.points) {
            const id = key(p)
            if (!index.has(id)) index.set(id, new Set())
            index.get(id)!.add(e)
        }
    return ends.flatMap(({ section, end, lanes, points }) => {
        if (lanes[0].is_junction_lane || points.some((p) => index.get(key(p))!.size > 1)) return []
        const axis = lanes.reduce((a, b) =>
            Math.abs(a.key.lane_id) <= Math.abs(b.key.lane_id) ? a : b,
        ).inner_boundary
        const origin = toThree(axis.at(end)!).sub(center)
        const dir = origin
            .clone()
            .sub(toThree(axis.at(end === 0 ? 1 : -2)!).sub(center))
            .setY(0)
            .normalize()
        if (!dir.lengthSq()) return []
        const side = new Vector3(-dir.z, 0, dir.x)
        const offsets = section.flatMap((s) =>
            [s.inner_boundary, s.outer_boundary].map((line) =>
                toThree(line.at(end)!).sub(center).sub(origin).dot(side),
            ),
        )
        const lo = Math.min(...offsets),
            hi = Math.max(...offsets)
        origin.addScaledVector(side, (hi + lo) / 2)
        // Keep the sight line clear through the last skyline block, even when
        // the street ends inside the map. Allow space for walks and verges.
        return [{ origin, dir, half: (hi - lo) / 2 + 5 }]
    })
}

// Project a lot onto the forward and lateral axes of each open half-strip.
// Conservative corner rejection is intentional at the start of the corridor.
export function protectedFrontage(
    corridors: ReturnType<typeof openCorridors>,
    x: number,
    z: number,
    w: number,
    d: number,
    a: number,
) {
    const c = Math.cos(a),
        s = Math.sin(a)
    return corridors.some(({ origin, dir, half }) => {
        const dx = x - origin.x,
            dz = z - origin.z
        const along = Math.abs(dir.x * c - dir.z * s),
            cross = Math.abs(dir.x * s + dir.z * c)
        return (
            dx * dir.x + dz * dir.z >= -(w * along + d * cross) / 2 - 1 &&
            Math.abs(dz * dir.x - dx * dir.z) <= half + (w * cross + d * along) / 2
        )
    })
}

// A station fits closer than the one-metre exclusion grid can resolve. Test
// its full roof footprint against the actual curb, walk and lane triangles.
export function clearBay(positions: Float32Array, x: number, z: number, a: number) {
    const c = Math.cos(a),
        s = Math.sin(a)
    const box = new Box3(new Vector3(-3, -1, -1.13), new Vector3(3, 1, 1.13))
    const t = new Triangle()
    const local = (v: Vector3, i: number) => {
        const u = positions[i] - x,
            vz = positions[i + 2] - z
        v.set(u * c - vz * s, 0, u * s + vz * c)
    }
    for (let i = 0; i < positions.length; i += 9) {
        if (
            Math.max(positions[i], positions[i + 3], positions[i + 6]) < x - 3.3 ||
            Math.min(positions[i], positions[i + 3], positions[i + 6]) > x + 3.3 ||
            Math.max(positions[i + 2], positions[i + 5], positions[i + 8]) < z - 3.3 ||
            Math.min(positions[i + 2], positions[i + 5], positions[i + 8]) > z + 3.3
        )
            continue
        local(t.a, i)
        local(t.b, i + 3)
        local(t.c, i + 6)
        if (box.intersectsTriangle(t)) return false
    }
    return true
}

export function stationBays(sections: RoadSurface[][], center: Vector3) {
    const bays: { x: number; z: number; a: number }[] = []
    for (const section of sections)
        for (const sign of [-1, 1]) {
            const side = section.filter(
                (l) => Math.sign(l.key.lane_id) === sign && !l.is_junction_lane,
            )
            const driving = side.filter((l) => l.kind === 'driving')
            if (driving.length < 2) continue
            const outer = (lanes: RoadSurface[]) =>
                lanes.reduce((l, r) => (Math.abs(l.key.lane_id) > Math.abs(r.key.lane_id) ? l : r))
            const lane = outer(driving),
                edge = outer(side)
            const length = lane.stations.at(-1) ?? 0
            if (length < 32) continue
            for (let i = 1; i < lane.stations.length - 1; i++) {
                if (Math.abs(lane.stations[i] - length / 2) > 9) continue
                const curb = toThree(lane.outer_boundary[i]).sub(center)
                const normal = curb.clone().sub(toThree(lane.inner_boundary[i]).sub(center)).setY(0)
                if (normal.length() < 2.8 || !edge.outer_boundary[i]) continue
                normal.normalize()
                const walk = toThree(edge.outer_boundary[i]).sub(center).sub(curb).dot(normal)
                if (walk > 4 || Math.abs(curb.y) > 0.25) continue
                const bend = lane.outer_boundary.some(
                    (point, j) =>
                        Math.abs(lane.stations[j] - lane.stations[i]) < 11 &&
                        Math.abs(toThree(point).sub(center).sub(curb).dot(normal)) > 0.17,
                )
                if (bend) continue
                const { x, z } = curb.addScaledVector(normal, Math.max(1.2, walk + 0.12) + 1.09)
                const a = Math.atan2(normal.x, normal.z)
                bays.push({ x, z, a })
            }
        }
    return bays
}
