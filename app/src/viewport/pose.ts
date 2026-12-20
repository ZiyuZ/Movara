import { MathUtils, Vector3 } from 'three'
import type { EntitySnapshot, Pose3, Frame } from '@/generated'
import { toThree } from '@/lib/coords'
import { frameBuffer } from '@/store/frameBuffer'
export type Sample = NonNullable<ReturnType<typeof frameBuffer.sample>>
// Match every actor and its tracking camera to the same instant in this R3F frame.
let renderTime = -1
let current: Sample | undefined
export function sampleForRender(elapsed: number) {
    if (elapsed !== renderTime) {
        current = frameBuffer.sample()
        renderTime = elapsed
    }
    return current
}
export function angle(from: number, to: number, alpha: number) {
    return from + Math.atan2(Math.sin(to - from), Math.cos(to - from)) * alpha
}
// Scratch angles are consumed before the next actor is sampled.
const angles: { yaw: number; roll: number; pitch: number; kind?: EntitySnapshot['kind'] } = {
    yaw: 0,
    roll: 0,
    pitch: 0,
}
const temp = new Vector3()
export function interpolate(a: Pose3, b: Pose3, t: number, center: Vector3, position: Vector3) {
    toThree(a.position, position).lerp(toThree(b.position, temp), t).sub(center)
    angles.yaw = angle(a.yaw, b.yaw, t)
    angles.roll = angle(a.roll, b.roll, t)
    angles.pitch = MathUtils.lerp(a.pitch, b.pitch, t)
    return angles
}
export function observedActor(frame: Frame, selected?: number) {
    let ego
    for (const entity of frame.snapshot.entities) {
        if (entity.id === selected) return entity
        if (entity.id === frame.ego_entity_id) ego = entity
    }
    return ego
}
export function actorPose(sample: Sample, center: Vector3, position: Vector3, selected?: number) {
    const b = observedActor(sample.to, selected)
    const id = b?.id
    const matches = (e: EntitySnapshot) => e.id === id
    if (!b) return
    const pose = interpolate(
        sample.from.snapshot.entities.find(matches)?.pose ?? b.pose,
        b.pose,
        sample.alpha,
        center,
        position,
    )
    pose.kind = b.kind
    return pose
}
