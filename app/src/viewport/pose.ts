import { MathUtils, Vector3 } from 'three'
import type { EntitySnapshot, Frame } from '@/generated'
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
export function interpolate(
    previous: EntitySnapshot,
    next: EntitySnapshot,
    sample: Sample,
    center: Vector3,
    position: Vector3,
) {
    const a = previous.pose,
        b = next.pose,
        t = sample.alpha
    toThree(a.position, position).lerp(toThree(b.position, temp), t).sub(center)
    const yawDelta = angle(a.yaw, b.yaw, 1) - a.yaw
    angles.yaw = a.yaw + yawDelta * t
    // Only the driven car reports true body-centre velocity and yaw rate.
    // Hermite interpolation preserves the turn-in tangent at both ends of a tick.
    const dt = sample.to.sim_time - sample.from.sim_time
    if (
        previous !== next &&
        dt > 0 &&
        dt <= 0.15 &&
        previous.control_mode === 'ExternalControl' &&
        next.control_mode === 'ExternalControl' &&
        previous.motion_status === 'Active' &&
        next.motion_status === 'Active'
    ) {
        const k = t * (1 - t)
        const start = dt * k * (1 - t),
            end = -dt * k * t,
            delta = k * (2 * t - 1)
        position.addScaledVector(toThree(previous.linear_velocity, temp), start)
        position.addScaledVector(toThree(next.linear_velocity, temp), end)
        position.addScaledVector(toThree(b.position, temp), delta)
        position.addScaledVector(toThree(a.position, temp), -delta)
        angles.yaw +=
            start * previous.angular_velocity.z + end * next.angular_velocity.z + delta * yawDelta
    }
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
        sample.from.snapshot.entities.find(matches) ?? b,
        b,
        sample,
        center,
        position,
    )
    pose.kind = b.kind
    return pose
}
