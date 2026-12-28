import { Box3, Triangle, type Vector3 } from 'three'
import type { PavementMark, Vec3 } from '@/generated'

// Index the pavement once in the horizontal plane. Checking the entire city
// at each candidate pier is prohibitive along a multi-kilometre viaduct.
// Retain the same 3D triangle test for ramps, sidewalks and underpasses.
export function pierCheck(positions: Float32Array, ground: number) {
    const cell = (x: number) => Math.floor(x / 24)
    const cells = new Map<number, Map<number, number[]>>()
    const large: number[] = []
    const triangle = new Triangle()
    function read(i: number) {
        triangle.a.fromArray(positions, i)
        triangle.b.fromArray(positions, i + 3)
        triangle.c.fromArray(positions, i + 6)
    }
    for (let i = 0; i + 8 < positions.length; i += 9) {
        read(i)
        const { a, b, c } = triangle
        const x0 = cell(Math.min(a.x, b.x, c.x))
        const x1 = cell(Math.max(a.x, b.x, c.x))
        const z0 = cell(Math.min(a.z, b.z, c.z))
        const z1 = cell(Math.max(a.z, b.z, c.z))
        // Avoid dense grids for a single very long imported straight.
        if ((x1 - x0 + 1) * (z1 - z0 + 1) > 128) {
            large.push(i)
            continue
        }
        for (let x = x0; x <= x1; x++) {
            let column = cells.get(x)
            if (!column) cells.set(x, (column = new Map()))
            for (let z = z0; z <= z1; z++) {
                let ids = column.get(z)
                if (!ids) column.set(z, (ids = []))
                ids.push(i)
            }
        }
    }
    const probe = new Box3()
    const intersects = (i: number) => {
        read(i)
        return probe.intersectsTriangle(triangle)
    }
    return (p: Vector3, width: number) => {
        const radius = Math.hypot(width * 0.15, 0.76) + 0.2
        probe.min.set(p.x - radius, ground - 1, p.z - radius)
        probe.max.set(p.x + radius, p.y - 1.25, p.z + radius)
        for (let x = cell(probe.min.x); x <= cell(probe.max.x); x++) {
            const column = cells.get(x)
            if (!column) continue
            for (let z = cell(probe.min.z); z <= cell(probe.max.z); z++) {
                if (column.get(z)?.some(intersects)) return true
            }
        }
        return large.some(intersects)
    }
}

// Work in road coordinates. Match an edge to the length and elevation of
// a painted gore at the beginning/end of its span. Leave both barriers off
// until the crash cushion so a thin taper does not spawn two coincident rails.
export function railLimits(
    edge: Vec3[],
    stations: number[],
    gores: PavementMark[],
): [number, number] {
    const last = stations.length - 1
    let start = stations[0]
    let finish = stations[last]
    for (const mark of gores) {
        if (mark.kind !== 'gore' || !mark.contours?.length) continue
        for (const tail of [false, true]) {
            const base = tail ? last : 0
            const p = edge[base]
            const dx = mark.center.x - p.x
            const dy = mark.center.y - p.y
            const reach = Math.hypot(dx, dy)
            if (reach > Math.max(mark.length * 2, 28) || Math.abs(p.z - mark.center.z) > 1.5)
                continue
            const at = stations[base] + (tail ? -reach : reach)
            let matched = false
            for (let i = 1; i <= last; i++) {
                if (stations[i - 1] > at || stations[i] < at) continue
                const a = edge[i - 1]
                const b = edge[i]
                const k = (at - stations[i - 1]) / (stations[i] - stations[i - 1])
                matched =
                    Math.hypot(
                        a.x + (b.x - a.x) * k - mark.center.x,
                        a.y + (b.y - a.y) * k - mark.center.y,
                        a.z + (b.z - a.z) * k - mark.center.z,
                    ) <=
                    mark.width / 2 + 0.22
                break
            }
            if (!matched) continue
            if (tail) finish = Math.min(finish, at - mark.length / 2)
            else start = Math.max(start, at + mark.length / 2)
        }
    }
    return [start, finish]
}

// Keep the visible deck and its beams within one centimetre of the input
// samples. Do not change the original lane surface, elevation or simulation.
export function deckSpans(left: Vec3[], right: Vec3[], s: number[], splits: number[]) {
    const stops = [0]
    function aligned(a: number, b: number) {
        for (const line of [left, right]) {
            const p = line[a],
                q = line[b]
            for (let i = a + 1; i < b; i++) {
                const t = (s[i] - s[a]) / (s[b] - s[a])
                const l = line[i]
                if (
                    (l.x - p.x - t * (q.x - p.x)) ** 2 +
                        (l.y - p.y - t * (q.y - p.y)) ** 2 +
                        (l.z - p.z - t * (q.z - p.z)) ** 2 >
                    0.01 ** 2
                )
                    return false
            }
        }
        return true
    }
    const width = (i: number) => Math.hypot(left[i].x - right[i].x, left[i].y - right[i].y)
    let a = 0
    for (let i = 2; i < left.length; i++) {
        if (
            s[i] - s[a] > 11 ||
            i - a > 64 ||
            splits.some((v) => s[a] < v && s[i] > v) ||
            Math.abs(width(a) - width(i)) > 0.06 ||
            !aligned(a, i)
        ) {
            a = i - 1
            stops.push(a)
        }
    }
    if (left.length > 1) stops.push(left.length - 1)
    return stops
}
