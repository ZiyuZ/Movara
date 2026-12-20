import { MathUtils, Vector3 } from 'three'
import type { EntitySnapshot, Pose3 } from '@/generated'
import { toThree } from '@/lib/coords'
import { frameBuffer } from '@/store/frameBuffer'
export type Sample = NonNullable<ReturnType<typeof frameBuffer.sample>>
export function angle(from: number, to: number, alpha: number) {
    return from + Math.atan2(Math.sin(to - from), Math.cos(to - from)) * alpha
}
// Scratch angles are consumed before the next actor is sampled.
const angles = { yaw: 0, roll: 0, pitch: 0 }
const temp = new Vector3()
export function interpolate(a: Pose3, b: Pose3, t: number, center: Vector3, position: Vector3) {
    toThree(a.position, position).lerp(toThree(b.position, temp), t).sub(center)
    angles.yaw = angle(a.yaw, b.yaw, t)
    angles.roll = angle(a.roll, b.roll, t)
    angles.pitch = MathUtils.lerp(a.pitch, b.pitch, t)
    return angles
}
export function egoPose(sample: Sample, center: Vector3, position: Vector3) {
    const id = sample.to.ego_entity_id
    const matches = (e: EntitySnapshot) => e.id === id
    const b = sample.to.snapshot.entities.find(matches)
    if (!b) return
    return interpolate(
        sample.from.snapshot.entities.find(matches)?.pose ?? b.pose,
        b.pose,
        sample.alpha,
        center,
        position,
    )
}
