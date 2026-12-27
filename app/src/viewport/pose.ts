import { addEffect } from '@react-three/fiber'
import { MathUtils, Vector3 } from 'three'
import type { EntitySnapshot, Frame } from '@/generated'
import { toThree } from '@/lib/coords'
import { frameBuffer } from '@/store/frameBuffer'
export type Sample = NonNullable<ReturnType<typeof frameBuffer.sample>>
// R3F passes the browser's display timestamp here. Sampling at callback execution
// time instead makes main-thread scheduling jitter visible as changes in speed.
let current: Sample | undefined
const detach = addEffect((timestamp) => {
    current = frameBuffer.sample(timestamp)
})
if (import.meta.hot) import.meta.hot.dispose(detach)
export function sampleForRender() {
    return current
}
export function indicatorLit(time: number) {
    return time % 1 < 0.52
}
export function angle(from: number, to: number, alpha: number) {
    return from + Math.atan2(Math.sin(to - from), Math.cos(to - from)) * alpha
}
// Scratch angles are consumed before the next actor is sampled.
const angles: {
    id: number
    yaw: number
    roll: number
    pitch: number
    actor?: EntitySnapshot
    kind?: EntitySnapshot['kind']
} = {
    id: 0,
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
    // Follow the velocity tangents through bends, including rule-driven cars.
    // Only the driven car supplies a measured yaw rate.
    const dt = sample.to.sim_time - sample.from.sim_time
    if (
        previous !== next &&
        dt > 0 &&
        dt <= 0.15 &&
        previous.control_mode === next.control_mode &&
        (next.control_mode === 'ExternalControl' ||
            (next.control_mode === 'CoreRuleCruise' && next.kind.endsWith('Vehicle'))) &&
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
        if (next.control_mode === 'ExternalControl')
            angles.yaw +=
                start * previous.angular_velocity.z +
                end * next.angular_velocity.z +
                delta * yawDelta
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
    return ego ?? frame.snapshot.entities.find((e) => e.motion_status === 'Active')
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
    pose.actor = b
    pose.id = b.id
    pose.kind = b.kind
    return pose
}

// The camera and the actor budget must agree on the destination even while
// the actual eye is still hundreds of metres above the selected actor.
export function followEye(
    eye: Vector3,
    forward: Vector3,
    point: Vector3,
    yaw: number,
    pitch: number,
    hood: boolean,
    light: boolean,
    actor?: EntitySnapshot,
) {
    forward.set(Math.cos(yaw), -Math.tan(pitch), -Math.sin(yaw)).normalize()
    const length = actor && 'Rectangle' in actor.footprint ? actor.footprint.Rectangle.length : 4.4
    const extra = Math.max(0, length - 4.4)
    const rise = light ? 0 : Math.max(0, (actor?.height ?? 1.5) - 1.5)
    eye.copy(point).addScaledVector(
        forward,
        hood ? 0.72 + extra * 0.67 : light ? -4.1 : -8.6 - extra * 0.85,
    )
    eye.y += hood ? 1.47 + rise * 0.65 : light ? 2.35 : 4.45 + rise
}
