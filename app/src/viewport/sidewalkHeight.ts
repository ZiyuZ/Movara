import { MathUtils, Triangle, Vector3 } from 'three'
import type { EntitySnapshot, NetworkView, Vec3 } from '@/generated'
import { toThree } from '@/lib/coords'
import { nearby } from './nearby'
import { compactStrip, curbHeight, sidewalkStrips } from './surfaces'

// Crossing starts at the waiting point, often well behind the kerb. Sample the
// rendered walk footprint at the interpolated pose, including on replay seeks.
export function sidewalkHeight(view: NetworkView, center: Vector3) {
    const faces: Triangle[] = []
    const local = (p: Vec3) => toThree(p).sub(center)
    sidewalkStrips(view, (inner, outer) => {
        const [a, b] = compactStrip(inner, outer)
        if (a.length < 2 || a.length !== b.length) return
        let left = local(a[0]), right = local(b[0])
        for (let i = 1; i < a.length; i++) {
            const l = local(a[i]), r = local(b[i])
            faces.push(new Triangle(left, l, right), new Triangle(right, l, r))
            left = l
            right = r
        }
    })
    const reach = 0.48
    const candidates = nearby(faces, reach, ({ a, b, c }) => [
        a.clone().min(b).min(c), a.clone().max(b).max(c),
    ], 5)
    const nearest = new Vector3()
    return (point: Vector3, a: EntitySnapshot, e: EntitySnapshot, alpha: number) => {
        if (e.curb_fraction != null)
            return curbHeight * MathUtils.lerp(a.curb_fraction ?? e.curb_fraction, e.curb_fraction, alpha)
        const state = e.pedestrian_behavior
        if (!state) return 0
        if (e.control_mode !== 'ExternalControl' &&
            !('Crossing' in state || 'SuddenCross' in state)) return curbHeight
        let distance = reach
        for (const triangle of candidates(point)) {
            triangle.closestPointToPoint(point, nearest)
            // Reject walkways on another level. Keep the trailing foot on the
            // pavement for the first part of the step beyond the edge.
            if (!Number.isFinite(nearest.y) || Math.abs(nearest.y - point.y) > 0.3) continue
            distance = Math.min(distance, Math.hypot(nearest.x - point.x, nearest.z - point.z))
            if (distance < 0.12) return curbHeight
        }
        return curbHeight * (1 - MathUtils.smoothstep(distance, 0.12, reach))
    }
}
