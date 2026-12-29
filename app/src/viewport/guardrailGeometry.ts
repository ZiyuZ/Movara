import { Matrix4, Object3D, Vector3 } from 'three'
import type { StreetVisibility } from './streetVisibility'
import type { GuardrailRun } from '@/generated'
import { toThree } from '@/lib/coords'

type Span = {
    a: Vector3
    b: Vector3
    top: number
    station: number
    length: number
    first: number
    last: number
    pitch: number
    steps: number
}

// Merge only collinear road samples. Preserve the authored corners and
// grades and limit the distance over which posts can switch LOD together.
function simplify(points: Vector3[]) {
    const result = points.slice(0, 1)
    const ab = new Vector3(),
        ac = new Vector3()
    for (let i = 1; i + 1 < points.length; i++) {
        const a = result[result.length - 1]
        ab.subVectors(points[i], a)
        ac.subVectors(points[i + 1], a)
        const projection = ab.dot(ac)
        if (
            ac.lengthSq() <= 20 ** 2 &&
            projection > 0 &&
            projection < ac.lengthSq() &&
            ab.cross(ac).lengthSq() < 1e-9
        )
            continue
        result.push(points[i])
    }
    if (points.length > 1) result.push(points[points.length - 1])
    return result
}

export function railSpans(runs: GuardrailRun[], center: Vector3) {
    const spans: Span[] = []
    let posts = 0,
        pickets = 0
    for (const run of runs) {
        if (run.kind === 'Concrete') continue
        const line = simplify(run.points.map((p) => toThree(p).sub(center)))
        const total = line.reduce((s, p, i) => (i ? s + p.distanceTo(line[i - 1]) : 0), 0)
        if (total < 0.001) continue
        const bays = Math.max(1, Math.round(total / 3))
        const steps = Math.max(1, Math.round(total / bays / 0.2))
        const pitch = total / (bays * steps)
        posts += bays + 1
        pickets += bays * (steps - 1)
        let station = 0,
            first = 0
        for (let i = 1; i < line.length; i++) {
            const a = line[i - 1],
                b = line[i],
                length = a.distanceTo(b)
            if (length === 0) continue
            const last = Math.min(bays * steps, Math.floor((station + length + 1e-6) / pitch))
            spans.push({
                a,
                b,
                top: run.kind === 'Median' ? 1.12 : 0.88,
                station,
                length,
                first,
                last,
                pitch,
                steps,
            })
            first = last + 1
            station += length
        }
    }
    return { spans, posts, steel: 2 * spans.length + 2 * posts + pickets }
}

type Slot = 'steel' | 'base' | 'tape'

// Keep the top rail in every view. The vertical pickets become sub-pixel
// before the yellow markers and posts. Never restart spacing at a seam.
export function drawRails(
    spans: Span[],
    eye: Vector3 | undefined,
    put: (slot: Slot, m: Matrix4) => void,
    views?: StreetVisibility,
) {
    const box = new Object3D()
    const axis = new Vector3(1, 0, 0),
        dir = new Vector3()
    function add(slot: Slot, y: number, w: number, h: number, d: number) {
        box.position.y += y
        box.scale.set(w, h, d)
        box.updateMatrix()
        put(slot, box.matrix)
        box.position.y -= y
    }
    for (const { a, b, top, length, station, first, last, pitch, steps } of spans) {
        box.position.lerpVectors(a, b, 0.5)
        if (views?.revision && eye) {
            const pad = length * 0.5 + 22 + 0.06 * box.position.distanceTo(eye)
            if (!views.sees(box.position, pad)) continue
        }
        box.quaternion.setFromUnitVectors(axis, dir.subVectors(b, a).normalize())
        if (!eye) {
            add('steel', 0.12, length + 0.01, 0.05, 0.16)
            continue
        }
        const dist = box.position.distanceToSquared(eye)
        add('steel', top - 0.095, length + 0.008, 0.054, 0.05)
        if (dist > 480 ** 2) continue
        add('steel', 0.23, length + 0.008, 0.054, 0.05)
        if (dist > 325 ** 2) continue
        box.rotation.set(0, Math.atan2(a.z - b.z, b.x - a.x), 0)
        const detailed = dist < 170 ** 2
        const start = detailed ? first : Math.ceil(first / steps) * steps
        for (let k = start; k <= last; k += detailed ? 1 : steps) {
            box.position.lerpVectors(a, b, (pitch * k - station) / length)
            if (k % steps === 0) {
                add('base', 0.07, 0.36, 0.14, 0.3)
                add('steel', top / 2, 0.1, top, 0.1)
                if (detailed) add('steel', top - 0.018, 0.123, 0.036, 0.123)
                add('tape', top - 0.19, 0.104, 0.105, 0.104)
            } else add('steel', (top + 0.135) / 2, 0.025, top - 0.325, 0.025)
        }
    }
}
